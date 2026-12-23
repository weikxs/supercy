import AppKit

/// Raw key codes (`kVK_ANSI_*`, `kVK_F*` and the named keys), the same on every keyboard layout.
public enum KeyCode {
    public static let a: UInt16 = 0, s: UInt16 = 1, d: UInt16 = 2, f: UInt16 = 3, h: UInt16 = 4, g: UInt16 = 5
    public static let z: UInt16 = 6, x: UInt16 = 7, c: UInt16 = 8, v: UInt16 = 9, b: UInt16 = 11, q: UInt16 = 12
    public static let w: UInt16 = 13, e: UInt16 = 14, r: UInt16 = 15, y: UInt16 = 16, t: UInt16 = 17
    public static let o: UInt16 = 31, u: UInt16 = 32, i: UInt16 = 34, p: UInt16 = 35, l: UInt16 = 37, j: UInt16 = 38
    public static let k: UInt16 = 40, n: UInt16 = 45, m: UInt16 = 46

    public static let digit0: UInt16 = 29, digit1: UInt16 = 18, digit2: UInt16 = 19, digit3: UInt16 = 20
    public static let digit4: UInt16 = 21, digit5: UInt16 = 23, digit6: UInt16 = 22, digit7: UInt16 = 26
    public static let digit8: UInt16 = 28, digit9: UInt16 = 25

    public static let f1: UInt16 = 122, f2: UInt16 = 120, f3: UInt16 = 99, f4: UInt16 = 118, f5: UInt16 = 96
    public static let f6: UInt16 = 97, f7: UInt16 = 98, f8: UInt16 = 100, f9: UInt16 = 101, f10: UInt16 = 109
    public static let f11: UInt16 = 103, f12: UInt16 = 111

    public static let returnKey: UInt16 = 36, enter: UInt16 = 76, escape: UInt16 = 53, space: UInt16 = 49
    public static let delete: UInt16 = 51, forwardDelete: UInt16 = 117
    public static let left: UInt16 = 123, right: UInt16 = 124, down: UInt16 = 125, up: UInt16 = 126
    public static let comma: UInt16 = 43, leftBracket: UInt16 = 33, rightBracket: UInt16 = 30

    /// The digit keys 1–9 by their number.
    public static let numbers: [UInt16: Int] = [
        digit1: 1, digit2: 2, digit3: 3, digit4: 4, digit5: 5, digit6: 6, digit7: 7, digit8: 8, digit9: 9,
    ]
}

/// Which key to press for a letter in shortcuts sent to other apps (⌘V to paste): on layouts
/// such as Dvorak or AZERTY the letter is on another key than on a US keyboard.
public enum LayoutKey {
    /// Virtual key codes a keyboard layout maps (0–127).
    static let keyCodes: Range<UInt16> = 0..<128

    /// The key code that types `letter` by `translate` (what a key types on the current layout,
    /// with ⌘ held): the US key for it first, then the lowest other; `fallback` when none does.
    public static func code(typing letter: String, fallback: UInt16, translate: (UInt16) -> String?) -> UInt16 {
        let wanted = letter.lowercased()
        let candidates = [fallback] + keyCodes.filter { $0 != fallback }
        return candidates.first { translate($0)?.lowercased() == wanted } ?? fallback
    }
}

extension NSEvent.ModifierFlags {
    /// The modifiers shortcuts look at (⌘ ⌥ ⇧ ⌃): not Caps Lock, Fn or the numeric pad.
    public static let shortcutRelevant: NSEvent.ModifierFlags = [.command, .option, .shift, .control]
}
