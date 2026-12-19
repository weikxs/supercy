import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// Shows a shortcut and records a new one from the next key press.
struct ShortcutField: View {
    let title: String
    @Binding var text: String
    @State private var recording = false
    @State private var monitor: Any?

    var body: some View {
        HStack {
            Text(title)
            Spacer()
            Text(recording ? L10n.text(.pressShortcut) : (Shortcut(text: text)?.display ?? text))
                .font(.body.monospaced())
            Button(L10n.text(.recordShortcut)) { recording ? stop() : start() }
        }
        .onDisappear(perform: stop)
    }

    private func start() {
        recording = true
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            if let shortcut = Self.shortcut(from: event) {
                text = shortcut.text
                stop()
                return nil
            }
            return event
        }
    }

    private func stop() {
        recording = false
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil
    }

    static func shortcut(from event: NSEvent) -> Shortcut? {
        guard let key = Shortcut.key(forKeyCode: event.keyCode) else { return nil }
        let flags = event.modifierFlags
        var modifiers = Set<Shortcut.Modifier>()
        if flags.contains(.control) { modifiers.insert(.ctrl) }
        if flags.contains(.option) { modifiers.insert(.opt) }
        if flags.contains(.shift) { modifiers.insert(.shift) }
        if flags.contains(.command) { modifiers.insert(.cmd) }
        return Shortcut(modifiers: modifiers, key: key)
    }
}
