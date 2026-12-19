import AppKit
import ApplicationServices
import Carbon.HIToolbox
import ServiceManagement

/// Sends ⌘V with Core Graphics events. Needs the Accessibility permission, which is asked for
/// only when the user first wants Supercy to paste.
final class AccessibilityPaster: Pasting {
    var isTrusted: Bool { AXIsProcessTrusted() }

    func requestTrust() {
        let options = [kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary
        _ = AXIsProcessTrustedWithOptions(options)
    }

    func paste() {
        // Give the panel time to close so the front app has the keyboard again.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.08) {
            let source = CGEventSource(stateID: .combinedSessionState)
            let vKey = CGKeyCode(kVK_ANSI_V)
            let down = CGEvent(keyboardEventSource: source, virtualKey: vKey, keyDown: true)
            let up = CGEvent(keyboardEventSource: source, virtualKey: vKey, keyDown: false)
            down?.flags = .maskCommand
            up?.flags = .maskCommand
            down?.post(tap: .cgSessionEventTap)
            up?.post(tap: .cgSessionEventTap)
        }
    }
}
