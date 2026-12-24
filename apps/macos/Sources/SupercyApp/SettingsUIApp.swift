import AppKit


/// The settings process: shows the settings window, sends changes to the main process, and
/// quits when the window closes or the main process closes the pipe.
final class SettingsUIApp: NSObject, NSWindowDelegate {
    private var window: NSWindow?
    private var devices: DevicesViewModel?
    /// Matches each request to its own answer (a late answer is dropped, not taken for the next).
    private let replies = SettingsReplies(write: { line in
        // `write(contentsOf:)` throws on a closed pipe (SIGPIPE is ignored, see main.swift).
        try? FileHandle.standardOutput.write(contentsOf: Data((line + "\n").utf8))
    })

    func run(arguments: [String]) {
        let reader = LineReader(handle: FileHandle.standardInput)
        guard let first = reader.next(), let open = SettingsChannel.parseOpen(first) else { exit(1) }
        L10n.language = open.language
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            while let line = reader.next() { self?.deliver(line) }
            exit(0) // the main process closed the pipe or quit
        }
        let replies = self.replies
        let send: (String) -> Void = { line in replies.send(line) }
        let receive: () -> String? = { replies.receive() }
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
        replies.deliver(line)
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
