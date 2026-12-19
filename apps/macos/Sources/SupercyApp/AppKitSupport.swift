import AppKit

/// A borderless window that can still take the keyboard (overlays, editors).
class KeyableWindow: NSWindow {
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { true }
}

/// A panel that can take the keyboard even without a title bar (pins, the history).
class KeyablePanel: NSPanel {
    override var canBecomeKey: Bool { true }
}

extension NSScreen {
    /// Where windows go when no screen is known (a headless run).
    static let fallbackFrame = NSRect(x: 0, y: 0, width: 1440, height: 900)

    /// The screen with the pointer, else the main screen.
    static var underPointer: NSScreen? {
        let mouse = NSEvent.mouseLocation
        return screens.first { NSMouseInRect(mouse, $0.frame, false) } ?? main
    }

    /// The screen showing most of `frame`, else the main screen.
    static func mostOf(_ frame: CGRect) -> NSScreen? {
        let area = { (rect: CGRect) in rect.isNull ? 0 : rect.width * rect.height }
        return screens.max { area($0.frame.intersection(frame)) < area($1.frame.intersection(frame)) }
            .flatMap { area($0.frame.intersection(frame)) > 0 ? $0 : nil } ?? main
    }
}

extension NSPasteboardItem {
    /// One pasteboard item holding every entry that has data.
    convenience init(entries: [PasteboardEntry]) {
        self.init()
        for entry in entries {
            if let data = entry.data { setData(data, forType: NSPasteboard.PasteboardType(entry.type)) }
        }
    }
}

extension NSButton {
    /// A button showing the SF Symbol `symbol`, named from the strings table (without "…") for
    /// VoiceOver, with its shortcut in the tooltip.
    static func symbol(_ symbol: String, title: L10nKey, shortcut: String, target: AnyObject?,
                       action: Selector) -> NSButton {
        let label = L10n.text(title).replacingOccurrences(of: "…", with: "")
        let image = NSImage(systemSymbolName: symbol, accessibilityDescription: label) ?? NSImage()
        let button = NSButton(image: image, target: target, action: action)
        button.toolTip = "\(label) (\(shortcut))"
        button.setAccessibilityLabel(label)
        return button
    }
}

extension NSMenuItem {
    /// A menu item titled from the strings table, sent to `target`.
    convenience init(_ key: L10nKey, action: Selector?, target: AnyObject?, keyEquivalent: String = "") {
        self.init(title: L10n.text(key), action: action, keyEquivalent: keyEquivalent)
        self.target = target
    }
}

enum Alerts {
    /// Brings Supercy forward and tells the user something, with an optional detail.
    static func inform(_ key: L10nKey, detail: String? = nil) {
        let alert = NSAlert()
        alert.messageText = L10n.text(key)
        if let detail { alert.informativeText = detail }
        NSApp.activate(ignoringOtherApps: true)
        alert.runModal()
    }
}
