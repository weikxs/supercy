import AppKit
import SwiftUI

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
    private var settingsWindow: NSWindow?
    private var system: SystemIntegration = MacSystemIntegration()
    private let clock = SystemClock()
    private var measurement: MeasurementScript?
    /// Measurement baseline: keep the settings window and do not hand memory back (isolated
    /// measurement only, to compare against).
    private var baseline = false
    /// One-shot timer that hands freed memory back after a burst of copies.
    private var reliefTimer: Timer?
    private var settingsProcess: SettingsProcess?
    private var settingsUI: SettingsUIApp?
    private var launchMode: LaunchMode = .normal
    private static let reliefDelay: TimeInterval = 1
    /// Pins are kept a moment after the last change, so closing several encodes them once.
    private var pinsSaveTimer: Timer?
    private static let pinsSaveDelay: TimeInterval = 2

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
        launchMode = mode
        let keystore: Keystore
        switch mode {
        case .normal: keystore = KeychainKeystore()
        // Isolated measurements quit and relaunch with the same history: the key sits in a file
        // in the /tmp data directory.
        case .isolated: keystore = FileKeystore(directory: options.dataDirectory)
        case .trial: keystore = MemoryKeystore()
        }
        let pasteboard: PasteboardReading & PasteboardWriting =
            mode.readsSystemPasteboard ? SystemPasteboard() : InMemoryPasteboard()
        if !mode.allowsLoginItem { system = TrialSystemIntegration(base: system) }
        let engine = try SupercyEngine.open(dataDir: options.dataDirectory.path, keystore: keystore, nowMs: clock.nowMs())
        let settings = try engine.settings()
        L10n.language = UILanguage.resolve(settings.language)
        let controller = ClipboardController(engine: engine, pasteboard: pasteboard, frontApp: WorkspaceFrontApp(),
                                             paster: AccessibilityPaster(), scheduler: TimerScheduler(), clock: clock)
        let panel = HistoryPanelController(controller: controller, clock: clock)
        let statusItem = StatusItemController(controller: controller, panel: panel)
        statusItem.isTrial = mode == .trial
        panel.onOpenSettings = { [weak self] in self?.openSettings() }
        panel.onNeedsAccessibility = { [weak self] in self?.explainAccessibility() }
        baseline = mode == .isolated && ProcessInfo.processInfo.environment["SUPERCY_MEASURE_BASELINE"] == "1"
        if !baseline { panel.onClosed = { Self.releaseFreedMemory() } }
        statusItem.onOpenSettings = { [weak self] in self?.openSettings() }
        if mode.allowsUpdateCheck { statusItem.onCheckForUpdates = { [weak self] in self?.checkForUpdates() } }
        controller.onIngest = { [weak self, weak statusItem] _ in
            statusItem?.refresh()
            self?.scheduleRelief()
        }
        controller.onHistoryChange = { [weak statusItem] in statusItem?.refresh() }
        self.controller = controller
        self.panel = panel
        self.statusItem = statusItem
        if mode.allowsScreenCapture { setUpCapture(controller: controller, panel: panel, statusItem: statusItem) }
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
        if mode == .isolated, let scenario = ProcessInfo.processInfo.environment["SUPERCY_MEASURE"]
            .flatMap(MeasurementScript.Scenario.init(rawValue:)),
           let memory = pasteboard as? InMemoryPasteboard {
            panel.offscreen = true
            let script = MeasurementScript(controller: controller, pasteboard: memory, panel: panel,
                                           openSettings: { [weak self] in self?.openSettings(offscreen: true) },
                                           closeSettings: { [weak self] in
                                               self?.settingsWindow?.close()
                                               self?.settingsProcess?.close()
                                           })
            measurement = script
            script.run(scenario)
        }
    }

    /// Screenshots and pins: small objects only; windows and images exist only while in use.
    private func setUpCapture(controller: ClipboardController, panel: HistoryPanelController,
                              statusItem: StatusItemController) {
        let pins = PinsController()
        let output = CaptureOutput(controller: controller, pins: pins)
        pins.onCopy = { [weak output] image in output?.copy(image) }
        pins.onSave = { [weak output] image in output?.save(image) }
        pins.onCopyText = { [weak output] image in output?.copyText(in: image) }
        pins.onClosed = { Self.releaseFreedMemory() }
        pins.onChanged = { [weak self] in self?.scheduleSavePins() }
        do {
            if let saved = try controller.engine.savedPins() { pins.restore(saved) }
        } catch {
            NSLog("Supercy: the saved pins could not be read: %@", SettingsModel.message(error))
        }
        let editors = AnnotationEditors(output: output, pins: pins)
        editors.onClosed = { Self.releaseFreedMemory() }
        output.onEdit = { [weak editors] image, scale in editors?.open(image, scale: scale) }
        pins.onAnnotate = { [weak editors] image, scale in editors?.open(image, scale: scale) }
        panel.onAnnotateImage = { [weak editors] data in editors?.open(imageData: data) }
        self.editors = editors
        let capture = CaptureCoordinator(output: output, pins: pins)
        capture.onFinished = { Self.releaseFreedMemory() }
        panel.onPinImage = { [weak pins] data in pins?.pin(imageData: data) }
        panel.onPinText = { [weak pins] text in pins?.pin(text: text) }
        panel.onCopyText = { [weak output] data in output?.copyText(inImageData: data) }
        statusItem.capture = capture
        self.capture = capture
    }

    /// FR-8.15: one request to GitHub's public release information, only when asked.
    private func checkForUpdates() {
        let current = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "0"
        UpdateChecker(fetcher: URLSessionReleaseFetcher()).check(currentVersion: current) { result in
            let alert = NSAlert()
            switch result {
            case let .upToDate(version):
                alert.messageText = String(format: L10n.text(.upToDate), version)
            case let .available(release):
                alert.messageText = String(format: L10n.text(.updateAvailable), release.version)
                alert.informativeText = String(format: L10n.text(.updateAvailableDetail), current)
                alert.addButton(withTitle: L10n.text(.openReleasePage))
                alert.addButton(withTitle: L10n.text(.cancel))
            case .noRelease:
                alert.messageText = L10n.text(.noReleaseYet)
            case .failed:
                alert.messageText = L10n.text(.updateCheckFailed)
            }
            NSApp.activate(ignoringOtherApps: true)
            if alert.runModal() == .alertFirstButtonReturn, case let .available(release) = result {
                NSWorkspace.shared.open(release.page)
            }
        }
    }

    private func scheduleSavePins() {
        pinsSaveTimer?.invalidate()
        pinsSaveTimer = Timer.scheduledTimer(withTimeInterval: Self.pinsSaveDelay, repeats: false) { [weak self] _ in
            self?.pinsSaveTimer = nil
            guard let self, self.keepsPins, let pins = self.capture?.pins else { return }
            pins.archive { [weak self] data in self?.storePins(data) }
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
        settingsProcess?.close()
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

    /// Opens the settings in their own short-lived process (in-process only for the
    /// measurement baseline).
    private func openSettings(offscreen: Bool = false) {
        guard !baseline else {
            openSettingsInProcess(offscreen: offscreen)
            return
        }
        guard let controller else { return }
        let process = settingsProcess ?? SettingsProcess(
            store: EngineSettingsStore(engine: controller.engine),
            onSaved: { [weak self] settings in self?.settingsChanged(settings) },
            onExit: { Self.releaseFreedMemory() }
        )
        settingsProcess = process
        var arguments: [String] = []
        if launchMode == .trial { arguments.append("--trial") }
        if offscreen { arguments.append("--offscreen") }
        process.open(extraArguments: arguments)
    }

    /// The settings window inside this process (measurement baseline only).
    private func openSettingsInProcess(offscreen: Bool) {
        guard let controller, let model = try? SettingsModel(engine: controller.engine, system: system) else { return }
        model.onSaved = { [weak self] settings in self?.settingsChanged(settings) }
        let window = settingsWindow ?? NSWindow(contentRect: NSRect(x: 0, y: 0, width: 560, height: 520),
                                                styleMask: [.titled, .closable], backing: .buffered, defer: false)
        window.title = L10n.text(.settings).replacingOccurrences(of: "…", with: "")
        window.contentView = NSHostingView(rootView: SettingsView(model: model))
        window.isReleasedWhenClosed = false
        settingsWindow = window
        if offscreen {
            window.setFrameOrigin(NSPoint(x: -20_000, y: -20_000))
            window.orderFront(nil)
        } else {
            window.center()
            NSApp.activate(ignoringOtherApps: true)
            window.makeKeyAndOrderFront(nil)
        }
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

    private func settingsChanged(_ settings: Settings) {
        // The menu and the history panel are built when opened, so they show the new language next time.
        L10n.language = UILanguage.resolve(settings.language)
        controller?.applyPollInterval(settings.pollIntervalMs)
        statusItem?.apply(settings)
        if let hotKey { register(hotKey, settings.historyShortcut) }
        if let captureHotKey { register(captureHotKey, settings.captureShortcut) }
        statusItem?.captureShortcut = Shortcut(text: settings.captureShortcut)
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
