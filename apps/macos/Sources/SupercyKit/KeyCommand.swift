import AppKit

/// What a key press in the history panel does. The mapping is a pure function so it is
/// tested without a window.
public enum KeyCommand: Equatable {
    case moveUp, moveDown, close, togglePin, delete, clearHistory, clearAll, openSettings
    /// ⌥⌘↑ / ⌥⌘↓: move the selected pinned item among the pinned items.
    case movePinUp, movePinDown
    /// Choose the selected item; `plainText` and `copyOnly` from the modifiers.
    case choose(plainText: Bool?, copyOnly: Bool)
    /// ⌘1–⌘9.
    case selectNumber(Int)
    /// ⌃ + the letter of a pinned item.
    case pinKey(String)
    /// ⌥T: show the selected image on screen in a floating window.
    case pinToScreen
    /// ⌘⇧C: copy the text in the selected image.
    case copyText
    /// ⌘E: edit the selected item — annotate an image, or change a text before pasting it.
    case edit
    /// ⌘O: open the selected link in the browser.
    case openLink
    /// ⇧↑ / ⇧↓: grow or shrink the selection.
    case extendUp, extendDown
    /// ⌘M pastes the selected rows merged into one text; ⌥⌘M copies it.
    case merge(copyOnly: Bool)
    /// ⌘[ / ⌘]: list the previous or next of the history and the snippet groups.
    case previousSource, nextSource
    /// ⌘D: add the selected text to a snippet group.
    case addToSnippets
    /// ⌘N: write a new snippet in the listed group.
    case newSnippet

    /// The command for a key press, or `nil` to let the search field have it.
    public static func from(keyCode: UInt16, modifiers: NSEvent.ModifierFlags) -> KeyCommand? {
        let flags = modifiers.intersection(.shortcutRelevant)
        switch keyCode {
        case KeyCode.up where flags == .shift: return .extendUp
        case KeyCode.down where flags == .shift: return .extendDown
        case KeyCode.leftBracket where flags == .command: return .previousSource
        case KeyCode.rightBracket where flags == .command: return .nextSource
        case KeyCode.d where flags == .command: return .addToSnippets
        case KeyCode.n where flags == .command: return .newSnippet
        case KeyCode.m where flags == .command: return .merge(copyOnly: false)
        case KeyCode.m where flags == [.option, .command]: return .merge(copyOnly: true)
        case KeyCode.up where flags == [.option, .command]: return .movePinUp
        case KeyCode.down where flags == [.option, .command]: return .movePinDown
        case KeyCode.up: return .moveUp
        case KeyCode.down: return .moveDown
        case KeyCode.escape: return .close
        case KeyCode.returnKey, KeyCode.enter: return chooseCommand(flags)
        case KeyCode.delete: return deleteCommand(flags)
        case KeyCode.p where flags == .option: return .togglePin
        case KeyCode.t where flags == .option: return .pinToScreen
        case KeyCode.c where flags == [.command, .shift]: return .copyText
        case KeyCode.e where flags == .command: return .edit
        case KeyCode.o where flags == .command: return .openLink
        case KeyCode.comma where flags == .command: return .openSettings
        default: break
        }
        if flags == .command, let number = KeyCode.numbers[keyCode] { return .selectNumber(number) }

        if flags == .control, let key = Shortcut.key(forKeyCode: keyCode), key.count == 1, key.first?.isLetter == true {
            return .pinKey(key)
        }
        return nil
    }

    private static func chooseCommand(_ flags: NSEvent.ModifierFlags) -> KeyCommand? {
        switch flags {
        case []: return .choose(plainText: nil, copyOnly: false)
        case .option: return .choose(plainText: nil, copyOnly: true)
        case [.option, .shift]: return .choose(plainText: true, copyOnly: false)
        default: return nil
        }
    }

    private static func deleteCommand(_ flags: NSEvent.ModifierFlags) -> KeyCommand? {
        switch flags {
        case .option: return .delete
        case [.option, .command]: return .clearHistory
        case [.option, .command, .shift]: return .clearAll
        default: return nil
        }
    }
}
