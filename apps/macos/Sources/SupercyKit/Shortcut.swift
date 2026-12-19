import Foundation

/// A keyboard shortcut stored as text, such as `shift+cmd+v`, with its Carbon key code and
/// modifier flags for registering a global hot key.
public struct Shortcut: Equatable {
    public enum Modifier: String, CaseIterable {
        case ctrl, opt, shift, cmd

        /// Carbon modifier flag (`controlKey`, `optionKey`, `shiftKey`, `cmdKey`).
        public var carbonFlag: UInt32 {
            switch self {
            case .cmd: return 1 << 8
            case .shift: return 1 << 9
            case .opt: return 1 << 11
            case .ctrl: return 1 << 12
            }
        }

        /// How macOS writes it.
        public var symbol: String {
            switch self {
            case .ctrl: return "⌃"
            case .opt: return "⌥"
            case .shift: return "⇧"
            case .cmd: return "⌘"
            }
        }
    }

    public let modifiers: Set<Modifier>
    /// The key: a lowercase letter, a digit, `space` or `f1`–`f12`.
    public let key: String

    public init?(modifiers: Set<Modifier>, key: String) {
        let key = key.lowercased()
        guard !modifiers.isEmpty || key.hasPrefix("f"), Self.keyCodes[key] != nil else { return nil }
        self.modifiers = modifiers
        self.key = key
    }

    /// Parses `shift+cmd+v`; `nil` for anything else.
    public init?(text: String) {
        var parts = text.lowercased().split(separator: "+").map(String.init)
        guard let key = parts.popLast() else { return nil }
        var modifiers = Set<Modifier>()
        for part in parts {
            guard let modifier = Modifier(rawValue: part), modifiers.insert(modifier).inserted else { return nil }
        }
        self.init(modifiers: modifiers, key: key)
    }

    /// The stored form, modifiers in a fixed order.
    public var text: String {
        (Modifier.allCases.filter(modifiers.contains).map(\.rawValue) + [key]).joined(separator: "+")
    }

    /// How macOS shows it, such as `⇧⌘V`.
    public var display: String {
        Modifier.allCases.filter(modifiers.contains).map(\.symbol).joined() + key.uppercased()
    }

    public var carbonModifiers: UInt32 { modifiers.reduce(0) { $0 | $1.carbonFlag } }

    public var carbonKeyCode: UInt32 { UInt32(Self.keyCodes[key] ?? 0) }

    /// The key for a Carbon key code, if it is one Supercy supports.
    public static func key(forKeyCode code: UInt16) -> String? {
        keyCodes.first { $0.value == code }?.key
    }

    /// The keys a shortcut can use, by name.
    static let keyCodes: [String: UInt16] = [
        "a": KeyCode.a, "s": KeyCode.s, "d": KeyCode.d, "f": KeyCode.f, "h": KeyCode.h, "g": KeyCode.g,
        "z": KeyCode.z, "x": KeyCode.x, "c": KeyCode.c, "v": KeyCode.v, "b": KeyCode.b, "q": KeyCode.q,
        "w": KeyCode.w, "e": KeyCode.e, "r": KeyCode.r, "y": KeyCode.y, "t": KeyCode.t, "o": KeyCode.o,
        "u": KeyCode.u, "i": KeyCode.i, "p": KeyCode.p, "l": KeyCode.l, "j": KeyCode.j, "k": KeyCode.k,
        "n": KeyCode.n, "m": KeyCode.m,
        "0": KeyCode.digit0, "1": KeyCode.digit1, "2": KeyCode.digit2, "3": KeyCode.digit3, "4": KeyCode.digit4,
        "5": KeyCode.digit5, "6": KeyCode.digit6, "7": KeyCode.digit7, "8": KeyCode.digit8, "9": KeyCode.digit9,
        "space": KeyCode.space,
        "f1": KeyCode.f1, "f2": KeyCode.f2, "f3": KeyCode.f3, "f4": KeyCode.f4, "f5": KeyCode.f5, "f6": KeyCode.f6,
        "f7": KeyCode.f7, "f8": KeyCode.f8, "f9": KeyCode.f9, "f10": KeyCode.f10, "f11": KeyCode.f11,
        "f12": KeyCode.f12,
    ]

}
