import AppKit


/// The settings process: shows the settings window, sends changes to the main process, and
/// quits when the window closes or the main process closes the pipe.
final class SettingsUIApp: NSObject, NSWindowDelegate {
    private var window: NSWindow?
    private var devices: DevicesViewModel?
    private let replies = DispatchSemaphore(value: 0)
    private var reply: String?
    private let lock = NSLock()

    func run(arguments: [String]) {
        let reader = LineReader(handle: FileHandle.standardInput)
        guard let first = reader.next(), let open = SettingsChannel.parseOpen(first) else { exit(1) }
        L10n.language = open.language
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            while let line = reader.next() { self?.deliver(line) }
            exit(0) // the main process closed the pipe or quit
        }
        let send: (String) -> Void = { line in
            FileHandle.standardOutput.write(Data((line + "\n").utf8))
        }
        let receive: () -> String? = { [weak self] in self?.awaitReply() }
        let store = RemoteSettingsStore(initial: open.settings, send: send, receive: receive)
        let base: SystemIntegration = MacSystemIntegration()
        let system = arguments.contains("--trial") ? TrialSystemIntegration(base: base) : base
        guard let model = try? SettingsModel(store: store, system: system) else { exit(1) }
        // The computer's name is only offered as this device's name; it goes nowhere else.
        let devices = open.sync ? DevicesViewModel(control: RemoteSyncControl(send: send, receive: receive),
                                                   scheduler: TimerScheduler(), clock: SystemClock(),
                                                   suggestedName: Host.current().localizedName) : nil
        self.devices = devices
        show(model, devices: devices, tab: SettingsTab.from(arguments: arguments), offscreen: arguments.contains("--offscreen"))
    }

    private func deliver(_ line: String) {
        // Said unasked: the devices page or the pairing asks again; never the answer awaited.
        if SettingsChannel.isSyncChanged(line) {
            DispatchQueue.main.async { [weak self] in self?.devices?.syncChanged() }
            return
        }
        lock.lock()
        reply = line
        lock.unlock()
        replies.signal()
    }

    /// Waits for the main process's answer to a save (it answers at once; 5 s is generous).
    private func awaitReply() -> String? {
        guard replies.wait(timeout: .now() + 5) == .success else { return nil }
        lock.lock(); defer { lock.unlock() }
        return reply
    }

    private func show(_ model: SettingsModel, devices: DevicesViewModel?, tab: SettingsTab, offscreen: Bool) {
        let window = SettingsWindow.make()
        window.delegate = self
        self.window = window
        SettingsWindow.show(model, devices: devices, tab: tab, in: window, offscreen: offscreen)
    }

    func windowWillClose(_ notification: Notification) {
        exit(0)
    }
}
