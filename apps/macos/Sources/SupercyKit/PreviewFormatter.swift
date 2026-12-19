import Foundation

/// Turns item previews into what the list shows.
public enum PreviewFormatter {
    /// The row title: the preview on one line, with special characters shown when asked. It
    /// is as long as the preview (rows cut it to the user's length), and every character keeps
    /// its UTF-16 length so the core's highlight ranges still fit.
    public static func title(_ preview: String, showSpecialChars: Bool) -> String {
        let safe = displayable(preview)
        if showSpecialChars { return visible(safe) }
        let text = oneLine(safe)
        // Only trailing space is trimmed: trimming the start would shift the highlight ranges.
        return String(text.reversed().drop(while: \.isWhitespace).reversed())
    }

    /// A CRLF is two UTF-16 units: it becomes a zero-width space and the symbol or space.
    private static let crlfFiller = "\u{200B}"

    /// Line breaks and tabs as spaces.
    static func oneLine(_ text: String) -> String {
        var result = ""
        result.reserveCapacity(text.utf8.count)
        for char in text {
            switch char {
            case "\r\n": result += crlfFiller + " "
            case "\n", "\t", "\r": result.append(" ")
            default: result.append(char)
            }
        }
        return result
    }

    /// Spaces, tabs and line breaks as visible symbols, keeping each character's UTF-16 length
    /// so highlight ranges stay valid.
    public static func visible(_ text: String) -> String {
        var result = ""
        result.reserveCapacity(text.utf8.count)
        for char in text {
            switch char {
            case " ": result.append("·")
            case "\t": result.append("⇥")
            case "\n", "\r": result.append("↩")
            case "\r\n": result += crlfFiller + "↩"
            default: result.append(char)
            }
        }
        return result
    }

    /// Shown in place of characters that must not be rendered.
    static let placeholder: Character = "□"

    /// The text with U+FFFC (the attachment placeholder in rich text) and control characters
    /// other than line breaks and tabs replaced by `placeholder`, one for one: several U+FFFC
    /// in a line can hang CoreText, and control characters have no glyph.
    public static func displayable(_ text: String) -> String {
        guard text.unicodeScalars.contains(where: isUnrenderable) else { return text }
        return String(text.map { char -> Character in
            char.unicodeScalars.contains(where: isUnrenderable) ? placeholder : char
        })
    }

    private static func isUnrenderable(_ scalar: Unicode.Scalar) -> Bool {
        switch scalar {
        case "\n", "\r", "\t": return false
        case "\u{FFFC}": return true
        default: return scalar.properties.generalCategory == .control
        }
    }

    /// File size for people: `512 B`, `1.2 KB`, `3.4 MB`.
    public static func size(_ bytes: UInt64) -> String {
        ByteCountFormatter.string(fromByteCount: Int64(clamping: bytes), countStyle: .file)
    }
}
