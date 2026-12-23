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
            let vKey = Self.pasteKeyCode()
            let down = CGEvent(keyboardEventSource: source, virtualKey: vKey, keyDown: true)
            let up = CGEvent(keyboardEventSource: source, virtualKey: vKey, keyDown: false)
            down?.flags = .maskCommand
            up?.flags = .maskCommand
            down?.post(tap: .cgSessionEventTap)
            up?.post(tap: .cgSessionEventTap)
        }
    }

    /// The key that types "v" with ⌘ held on the current keyboard layout (on Dvorak or AZERTY it
    /// is not the key marked V on a US keyboard); `kVK_ANSI_V` when the layout has none or
    /// cannot be read. Call on the main thread.
    static func pasteKeyCode() -> CGKeyCode {
        let fallback = UInt16(kVK_ANSI_V)
        guard let source = TISCopyCurrentKeyboardLayoutInputSource()?.takeRetainedValue(),
              let property = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData) else {
            return CGKeyCode(fallback)
        }
        let layoutData = Unmanaged<CFData>.fromOpaque(property).takeUnretainedValue()
        return withExtendedLifetime(source) { () -> CGKeyCode in
            guard let bytes = CFDataGetBytePtr(layoutData) else { return CGKeyCode(fallback) }
            let layout = UnsafeRawPointer(bytes).assumingMemoryBound(to: UCKeyboardLayout.self)
            return CGKeyCode(LayoutKey.code(typing: "v", fallback: fallback) { Self.translate($0, layout: layout) })
        }
    }

    /// What `keyCode` types with ⌘ held on `layout`, dead keys ignored.
    private static func translate(_ keyCode: UInt16, layout: UnsafePointer<UCKeyboardLayout>) -> String? {
        var deadKeyState: UInt32 = 0
        var length = 0
        let capacity = 4
        var characters = [UniChar](repeating: 0, count: capacity)
        let commandHeld = UInt32((cmdKey >> 8) & 0xFF)
        let status = UCKeyTranslate(layout, keyCode, UInt16(kUCKeyActionDown), commandHeld, UInt32(LMGetKbdType()),
                                    OptionBits(kUCKeyTranslateNoDeadKeysMask), &deadKeyState,
                                    capacity, &length, &characters)
        guard status == noErr, length > 0 else { return nil }
        return String(utf16CodeUnits: characters, count: length)
    }
}
