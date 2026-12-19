import AppKit
import SwiftUI

/// The settings process: shows the settings window, sends changes to the main process, and
/// quits when the window closes or the main process closes the pipe.
final class SettingsUIApp: NSObject, NSWindowDelegate {
    private var window: NSWindow?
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
        let store = RemoteSettingsStore(initial: open.settings, send: { line in
            FileHandle.standardOutput.write(Data((line + "\n").utf8))
        }, receive: { [weak self] in self?.awaitReply() })
        let base: SystemIntegration = MacSystemIntegration()
        let system = arguments.contains("--trial") ? TrialSystemIntegration(base: base) : base
        guard let model = try? SettingsModel(store: store, system: system) else { exit(1) }
        show(model, offscreen: arguments.contains("--offscreen"))
    }

    private func deliver(_ line: String) {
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

    private func show(_ model: SettingsModel, offscreen: Bool) {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 560, height: 520),
                              styleMask: [.titled, .closable], backing: .buffered, defer: false)
        window.title = L10n.text(.settings).replacingOccurrences(of: "…", with: "")
        window.contentView = NSHostingView(rootView: SettingsView(model: model))
        window.delegate = self
        self.window = window
        if offscreen {
            window.setFrameOrigin(NSPoint(x: -20_000, y: -20_000))
            window.orderFront(nil)
        } else {
            window.center()
            NSApp.activate(ignoringOtherApps: true)
            window.makeKeyAndOrderFront(nil)
        }
    }

    func windowWillClose(_ notification: Notification) {
        exit(0)
    }
}
