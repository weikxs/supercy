import AppKit

/// Wires everything together according to the launch mode (see `LaunchMode`): the isolated mode
/// never touches the user's clipboard, keychain or shortcuts; the trial reads the real clipboard
/// but keeps everything under /tmp and never uses the keychain or login items.
final class AppDelegate: NSObject, NSApplicationDelegate {
    private var controller: ClipboardController?
    private var statusItem: StatusItemController?
    private var panel: HistoryPanelController?
    private var hotKey: HotKey?
    private var captureHotKey: HotKey?
    /// Screenshots and pins (not in the isolated mode).
    private var capture: CaptureCoordinator?
    private var editors: AnnotationEditors?
    private var settingsPresenter: SettingsPresenter?
    /// Sync with paired devices (not in the isolated mode).
    private var sync: SyncCoordinator?
    private var system: SystemIntegration = MacSystemIntegration()
    private let clock = SystemClock()
    private var measurement: MeasurementScript?
    /// Measurement baseline: keep the settings window and do not hand memory back (isolated
    /// measurement only, to compare against).
    private var baseline = false
    /// One-shot timer that hands freed memory back after a burst of copies.
    private var reliefTimer: Timer?
    private var settingsUI: SettingsUIApp?
    private static let reliefDelay: TimeInterval = 1
    /// Pins are kept a moment after the last change, so closing several encodes them once.
    private var pinsSaveTimer: Timer?
    private static let pinsSaveDelay: TimeInterval = 2
    /// Counts pins saves: an archive encoded off the main thread is kept only when no later
    /// save started meanwhile, so an older archive finishing last never replaces a newer one.
    private var pinsGeneration = SaveGeneration()
    /// Whether the open pins are kept for the next start, as last saved in the settings.
    private var restoresPins = false

    func applicationDidFinishLaunching(_ notification: Notification) {
        if CommandLine.arguments.contains("--settings-ui") {
            let ui = SettingsUIApp()
            settingsUI = ui
            ui.run(arguments: CommandLine.arguments)
            return
        }
        let parsed = LaunchOptions.parse(
            arguments: CommandLine.arguments,
            environment: ProcessInfo.processInfo.environment,
            defaultDataDirectory: LaunchOptions.standardDataDirectory()
        )
        switch parsed {
        case let .success(options):
            do {
                try start(options)
            } catch {
                fail(SettingsModel.message(error))
            }
        case .failure(.conflictingModes):
            fail("--isolated and --trial cannot be used together.")
        case .failure(.needsTemporaryDataDirectory):
            fail("This mode needs SUPERCY_DATA_DIR under /tmp.")
        case .failure(.trialNeedsTemporaryHome):
            fail("The trial needs HOME (and CFFIXED_USER_HOME) under /tmp; start it with apps/macos/scripts/trial.sh.")
        }
    }

    private func start(_ options: LaunchOptions) throws {
        let mode = options.mode
        let keystore = Self.keystore(for: options)
        let pasteboard: PasteboardReading & PasteboardWriting =
            mode.readsSystemPasteboard ? SystemPasteboard() : InMemoryPasteboard()
        if !mode.allowsLoginItem { system = TrialSystemIntegration(base: system) }
        let engine = try SupercyEngine.open(dataDir: options.dataDirectory.path, keystore: keystore, nowMs: clock.nowMs())
        let settings = try engine.settings()
        restoresPins = settings.restorePins
        L10n.language = UILanguage.resolve(settings.language)
        // The real pasteboard's data is read off the main thread; the in-memory one at once.
        let worker: Working = mode.readsSystemPasteboard
            ? QueueWorker(label: "io.github.weikxs.supercy.pasteboard") as Working : InlineWorker()
        let controller = ClipboardController(engine: engine, pasteboard: pasteboard, frontApp: WorkspaceFrontApp(),
                                             paster: AccessibilityPaster(), scheduler: TimerScheduler(), clock: clock,
                                             worker: worker)
        let panel = HistoryPanelController(controller: controller, clock: clock)
        let statusItem = StatusItemController(controller: controller, panel: panel)
        statusItem.isTrial = mode == .trial
        panel.onOpenSettings = { [weak self] in self?.openSettings() }
        panel.onNeedsAccessibility = { [weak self] in self?.explainAccessibility() }
        baseline = mode == .isolated && ProcessInfo.processInfo.environment["SUPERCY_MEASURE_BASELINE"] == "1"
        if !baseline { panel.onClosed = { Self.releaseFreedMemory() } }
        statusItem.onOpenSettings = { [weak self] in self?.openSettings() }
        if mode.allowsUpdateCheck { statusItem.onCheckForUpdates = { UpdateAlert.check() } }
        controller.onIngest = { [weak self, weak statusItem] outcome in
            // A stored or updated copy refreshes the menu bar once, through onHistoryChange.
            switch outcome {
            case .stored, .updated: break
            default: statusItem?.refresh()
            }
            self?.scheduleRelief()
        }
        controller.onHistoryChange = { [weak statusItem] in statusItem?.refresh() }
        self.controller = controller
        self.panel = panel
        self.statusItem = statusItem
        let sync = mode.allowsSync ? SyncCoordinator(engine: engine, clock: clock) : nil
        self.sync = sync
        settingsPresenter = SettingsPresenter(engine: engine, system: system, launchMode: mode, inProcess: baseline,
                                              sync: sync?.control,
                                              onSaved: { [weak self] settings in self?.settingsChanged(settings) })
        if mode.allowsScreenCapture {
            let wiring = CaptureWiring(controller: controller, panel: panel, statusItem: statusItem,
                                       onPinsChanged: { [weak self] in self?.scheduleSavePins() })
            capture = wiring.capture
            editors = wiring.editors
        }
        if mode.registersGlobalShortcut {
            let hotKey = HotKey { [weak self] in self?.panel?.toggle(near: self?.statusItem?.button) }
            register(hotKey, settings.historyShortcut)
            self.hotKey = hotKey
            if capture != nil {
                let captureHotKey = HotKey { [weak self] in self?.capture?.start() }
                register(captureHotKey, settings.captureShortcut)
                self.captureHotKey = captureHotKey
            }
        }
        statusItem.captureShortcut = Shortcut(text: settings.captureShortcut)
        statusItem.apply(settings)
        controller.start()
        if let sync { startSync(sync, settings: settings) }
        if mode == .isolated, let scenario = ProcessInfo.processInfo.environment["SUPERCY_MEASURE"]
            .flatMap(MeasurementScript.Scenario.init(rawValue:)),
           let memory = pasteboard as? InMemoryPasteboard {
            panel.offscreen = true
            let script = MeasurementScript(controller: controller, pasteboard: memory, panel: panel,
                                           openSettings: { [weak self] in self?.openSettings(offscreen: true) },
                                           closeSettings: { [weak self] in self?.settingsPresenter?.close() })
            measurement = script
            script.run(scenario)
        }
    }

    /// Where the history's key is kept: the login keychain only where the mode allows it.
    private static func keystore(for options: LaunchOptions) -> Keystore {
        if options.mode.usesLoginKeychain { return KeychainKeystore() }
        // Isolated measurements quit and relaunch with the same history: the key sits in a file
        // in the /tmp data directory. The trial keeps it in memory.
        if options.mode == .isolated { return FileKeystore(directory: options.dataDirectory) }
        return MemoryKeystore()
    }

    /// Wires sync to the clipboard, the history panel and the menu, then starts it.
    private func startSync(_ sync: SyncCoordinator, settings: Settings) {
        sync.onItemsReceived = { [weak self] toWrite in
            if let toWrite { self?.controller?.writeReceived(id: toWrite) }
            self?.statusItem?.refresh()
            self?.panel?.refreshIfShown()
        }
        sync.onStateChanged = { [weak self] state in self?.statusItem?.syncState = state }
        sync.onOpenDevices = { [weak self] in self?.openSettings(tab: .devices) }
        statusItem?.onOpenDevices = { [weak self] in self?.openSettings(tab: .devices) }
        sync.start(settings: settings)
    }

    private func scheduleSavePins() {
        pinsSaveTimer?.invalidate()
        pinsSaveTimer = Timer.scheduledTimer(withTimeInterval: Self.pinsSaveDelay, repeats: false) { [weak self] _ in
            self?.pinsSaveTimer = nil
            guard let self, self.keepsPins, let pins = self.capture?.pins else { return }
            let generation = self.pinsGeneration.next()
            pins.archive { [weak self] data in
                guard let self, self.pinsGeneration.isLatest(generation) else { return }
                self.storePins(data)
            }
        }
        pinsSaveTimer?.tolerance = 1
    }

    /// Whether the open pins are kept for the next start (FR-13.10).
    private var keepsPins: Bool {
        (try? controller?.engine.settings().restorePins) == true
    }

    /// Keeps the open pins now (when quitting).
    private func savePins() {
        pinsSaveTimer?.invalidate()
        pinsSaveTimer = nil
        _ = pinsGeneration.next() // an archive still being encoded is older than this one
        guard keepsPins else { return }
        storePins(capture?.pins.archive())
    }

    private func storePins(_ archive: Data?) {
        do {
            try controller?.engine.savePins(pins: archive)
        } catch {
            NSLog("Supercy: the pins could not be kept: %@", SettingsModel.message(error))
        }
    }

    func applicationWillTerminate(_ notification: Notification) {
        savePins()
        settingsPresenter?.close()
        sync?.stop()
        controller?.stop()
        guard let controller, (try? controller.engine.settings().clearOnQuit) == true else { return }
        do {
            _ = try controller.engine.clear(keepPinned: true)
        } catch {
            NSLog("Supercy: clearing the history on quit failed: %@", SettingsModel.message(error))
        }
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        // Opening Supercy again (Finder, Spotlight) shows the settings: the way back when the
        // menu bar icon is hidden.
        openSettings()
        return false
    }

    /// After copies stop for a moment, hands freed memory back (no timer runs otherwise).
    private func scheduleRelief() {
        guard !baseline else { return }
        reliefTimer?.invalidate()
        reliefTimer = Timer.scheduledTimer(withTimeInterval: Self.reliefDelay, repeats: false) { [weak self] _ in
            self?.reliefTimer = nil
            Self.releaseFreedMemory()
        }
        reliefTimer?.tolerance = 0.5
    }

    /// Returns freed heap pages to the system after a window closed, so the idle footprint
    /// goes back down instead of keeping the peak.
    static func releaseFreedMemory() {
        malloc_zone_pressure_relief(nil, 0)
    }

    private func openSettings(offscreen: Bool = false, tab: SettingsTab = .general) {
        settingsPresenter?.open(offscreen: offscreen, tab: tab)
    }

    private func settingsChanged(_ settings: Settings) {
        // The menu and the history panel are built when opened, so they show the new language next time.
        L10n.language = UILanguage.resolve(settings.language)
        // Pins open before "restore pins" was turned on are kept from now on, not only after
        // the next change to them.
        if settings.restorePins, !restoresPins { scheduleSavePins() }
        restoresPins = settings.restorePins
        controller?.applyPollInterval(settings.pollIntervalMs)
        panel?.settingsChanged()
        statusItem?.apply(settings)
        if let hotKey { register(hotKey, settings.historyShortcut) }
        if let captureHotKey { register(captureHotKey, settings.captureShortcut) }
        statusItem?.captureShortcut = Shortcut(text: settings.captureShortcut)
        sync?.settingsChanged(settings)
    }

    /// Registers a global shortcut; says so when another app already has it.
    private func register(_ hotKey: HotKey, _ text: String) {
        guard let shortcut = Shortcut(text: text), !hotKey.register(shortcut) else { return }
        NSLog("Supercy: the shortcut %@ could not be registered", shortcut.text)
        Alerts.inform(.shortcutUnavailable, detail: shortcut.text)
    }

    private func explainAccessibility() {
        let alert = NSAlert()
        alert.messageText = L10n.text(.needsAccessibilityTitle)
        alert.informativeText = L10n.text(.accessibilityExplanation)
        alert.addButton(withTitle: L10n.text(.openSystemSettings))
        alert.addButton(withTitle: L10n.text(.copyOnly))
        NSApp.activate(ignoringOtherApps: true)
        if alert.runModal() == .alertFirstButtonReturn {
            AccessibilityPaster().requestTrust()
            system.openAccessibilitySettings()
        }
    }

    private func fail(_ message: String) {
        let alert = NSAlert()
        alert.messageText = L10n.text(.appName)
        alert.informativeText = message
        alert.runModal()
        NSApp.terminate(nil)
    }
}
