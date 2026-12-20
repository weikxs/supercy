import AppKit
import SwiftUI

/// Opens the settings in their own short-lived process, or inside this one for the measurement
/// baseline (to compare against).
final class SettingsPresenter {
    private let engine: SupercyEngine
    private let system: SystemIntegration
    private let launchMode: LaunchMode
    private let inProcess: Bool
    private let onSaved: (Settings) -> Void
    /// Sync for the Devices tab; `nil` where sync is not available (no tab then).
    private let sync: EngineSyncControl?
    private var window: NSWindow?
    private var process: SettingsProcess?

    init(engine: SupercyEngine, system: SystemIntegration, launchMode: LaunchMode, inProcess: Bool,
         sync: EngineSyncControl?, onSaved: @escaping (Settings) -> Void) {
        self.engine = engine
        self.system = system
        self.launchMode = launchMode
        self.inProcess = inProcess
        self.sync = sync
        self.onSaved = onSaved
    }

    func open(offscreen: Bool = false, tab: SettingsTab = .general) {
        guard !inProcess else {
            openInProcess(offscreen: offscreen, tab: tab)
            return
        }
        let sync = self.sync
        let process = self.process ?? SettingsProcess(
            store: EngineSettingsStore(engine: engine),
            sync: sync,
            onSaved: onSaved,
            onExit: {
                // A pairing the closed window showed is cancelled with it.
                sync?.cancelPairingIfActive()
                AppDelegate.releaseFreedMemory()
            }
        )
        self.process = process
        sync?.onChange = { [weak process] in process?.syncChanged() }
        var arguments: [String] = []
        if launchMode == .trial { arguments.append("--trial") }
        if offscreen { arguments.append("--offscreen") }
        if tab != .general { arguments += ["--settings-tab", tab.rawValue] }
        process.open(extraArguments: arguments)
    }

    /// Closes the settings window and process, if open.
    func close() {
        window?.close()
        process?.close()
    }

    /// The settings window inside this process (measurement baseline only).
    private func openInProcess(offscreen: Bool, tab: SettingsTab) {
        guard let model = try? SettingsModel(engine: engine, system: system) else { return }
        model.onSaved = onSaved
        let window = self.window ?? SettingsWindow.make()
        window.isReleasedWhenClosed = false
        self.window = window
        let devices = sync.map {
            DevicesViewModel(control: $0, scheduler: TimerScheduler(), clock: SystemClock(),
                             suggestedName: Host.current().localizedName)
        }
        sync?.onChange = { [weak devices] in devices?.syncChanged() }
        SettingsWindow.show(model, devices: devices, tab: tab, in: window, offscreen: offscreen)
    }
}

/// The settings window, the same in the settings process and in this one.
enum SettingsWindow {
    static func make() -> NSWindow {
        NSWindow(contentRect: NSRect(x: 0, y: 0, width: 560, height: 560), styleMask: [.titled, .closable],
                 backing: .buffered, defer: false)
    }

    /// Shows `model` in `window`: in front, or out of sight for measurements.
    static func show(_ model: SettingsModel, devices: DevicesViewModel? = nil, tab: SettingsTab = .general,
                     in window: NSWindow, offscreen: Bool) {
        window.title = L10n.text(.settings).replacingOccurrences(of: "…", with: "")
        window.contentView = NSHostingView(rootView: SettingsView(model: model, devices: devices, tab: tab))
        if offscreen {
            window.setFrameOrigin(NSPoint(x: -20_000, y: -20_000))
            window.orderFront(nil)
        } else {
            window.center()
            NSApp.activate(ignoringOtherApps: true)
            window.makeKeyAndOrderFront(nil)
        }
    }
}
