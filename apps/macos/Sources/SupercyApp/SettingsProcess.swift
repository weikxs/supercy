import AppKit
import SwiftUI

/// Runs the settings screen in its own short-lived process (this executable with
/// `--settings-ui`), so the menu bar app never loads the settings' SwiftUI views and keeps its
/// memory low. The main process stays the only owner of the history: it validates and saves
/// every change sent over the pipe (see `SettingsChannel`).
final class SettingsProcess {
    private let store: SettingsStore
    private let sync: SyncControl?
    private let onSaved: (Settings) -> Void
    private let onExit: () -> Void
    private var process: Process?
    private var toChild: FileHandle?

    init(store: SettingsStore, sync: SyncControl?, onSaved: @escaping (Settings) -> Void, onExit: @escaping () -> Void) {
        self.store = store
        self.sync = sync
        self.onSaved = onSaved
        self.onExit = onExit
    }

    /// Opens the settings, or brings the open window forward.
    func open(extraArguments: [String]) {
        if let process, process.isRunning {
            NSRunningApplication(processIdentifier: process.processIdentifier)?.activate()
            return
        }
        guard let executable = Bundle.main.executableURL, let settings = try? store.load() else { return }
        let process = Process()
        let input = Pipe()
        let output = Pipe()
        process.executableURL = executable
        // AppKit's own texts in the window (text field menus, buttons) use the same language.
        process.arguments = ["--settings-ui"] + extraArguments + ["-AppleLanguages", "(\(L10n.language.localization))"]
        process.standardInput = input
        process.standardOutput = output
        // An earlier window's process can end after a new one started: only its own end counts.
        process.terminationHandler = { [weak self] ended in DispatchQueue.main.async { self?.finished(ended) } }
        do {
            try process.run()
        } catch {
            NSLog("Supercy: settings could not start: %@", error.localizedDescription)
            return
        }
        self.process = process
        toChild = input.fileHandleForWriting
        send(SettingsChannel.openMessage(settings, language: L10n.language, sync: sync != nil))
        readLines(from: output.fileHandleForReading)
    }

    /// Tells the settings that sync changed, so an open devices page or pairing asks again.
    func syncChanged() {
        guard process?.isRunning == true else { return }
        send(SettingsChannel.syncChangedMessage)
    }

    /// Closes the settings (closing the pipe asks the process to quit).
    func close() {
        try? toChild?.close()
        toChild = nil
    }

    private func readLines(from handle: FileHandle) {
        let reader = LineReader(handle: handle)
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            while let line = reader.next() {
                DispatchQueue.main.async { self?.handle(line) }
            }
        }
    }

    private func handle(_ line: String) {
        send(SettingsChannel.handle(line, store: store, sync: sync, saved: onSaved))
    }

    private func send(_ line: String) {
        try? toChild?.write(contentsOf: Data((line + "\n").utf8))
    }

    private func finished(_ ended: Process) {
        guard ended === process else { return }
        process = nil
        toChild = nil
        onExit()
    }
}
