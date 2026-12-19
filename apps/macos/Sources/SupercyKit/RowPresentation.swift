import AppKit

/// What a history row and the preview pane show, as plain values (no views), so the AppKit
/// panel stays thin and the formatting is tested.
public enum RowPresentation {
    /// Row height in points for rows without a thumbnail.
    public static let rowHeight: CGFloat = 26

    /// SF Symbol for an item kind.
    public static func symbol(_ kind: ItemKind) -> String {
        switch kind {
        case .text: return "text.alignleft"
        case .richText: return "textformat"
        case .url: return "link"
        case .image: return "photo"
        case .fileRef: return "doc"
        }
    }

    /// The kind's name, read out by VoiceOver for the row's icon.
    public static func kindName(_ kind: ItemKind) -> String {
        switch kind {
        case .text: return L10n.text(.kindText)
        case .richText: return L10n.text(.kindRichText)
        case .url: return L10n.text(.kindLink)
        case .image: return L10n.text(.kindImage)
        case .fileRef: return L10n.text(.kindFiles)
        }
    }

    /// The shortcut hint: ⌃ + letter for pinned items, ⌘1–⌘9 for the first nine rows.
    public static func hint(for item: ItemSummary, index: Int) -> String {
        if let key = item.pinKey { return "⌃" + key.uppercased() }
        return numberHint(index: index)
    }

    /// ⌘1–⌘9 for the first nine rows (0-based `index`), nothing for the rest.
    public static func numberHint(index: Int) -> String {
        (0..<9).contains(index) ? "⌘\(index + 1)" : ""
    }

    /// The row title with matches in bold.
    public static func title(for item: ItemSummary, showSpecialChars: Bool, fontSize: CGFloat,
                             maxLength: Int = defaultTitleLength) -> NSAttributedString {
        if item.kind == .image {
            let size = item.imageWidth.map { "\($0)×\(item.imageHeight ?? 0)" } ?? ""
            return NSAttributedString(string: "\(kindName(.image)) \(size)", attributes: [.font: fonts(ofSize: fontSize).regular])
        }
        let title = cut(PreviewFormatter.title(item.preview, showSpecialChars: showSpecialChars), to: maxLength)
        return highlighted(title, matches: item.matches, fontSize: fontSize)
    }

    /// The core's default longest title (its whole preview).
    public static let defaultTitleLength = 300

    /// `text` cut to `length` characters, with an ellipsis when something was cut (P-31).
    static func cut(_ text: String, to length: Int) -> String {
        guard length > 0, text.count > length else { return text }
        return String(text.prefix(length - 1)) + "…"
    }

    /// `text` with the UTF-16 `matches` in bold.
    public static func highlighted(_ text: String, matches: [TextRange], fontSize: CGFloat) -> NSAttributedString {
        let faces = fonts(ofSize: fontSize)
        let result = NSMutableAttributedString(string: text, attributes: [.font: faces.regular])
        for range in matches {
            let nsRange = NSRange(location: Int(range.location), length: Int(range.length))
            guard NSMaxRange(nsRange) <= result.length else { continue }
            result.addAttribute(.font, value: faces.bold, range: nsRange)
        }
        return result
    }

    /// Row fonts by size, made once: rows are laid out often, in one or two sizes.
    private static var fontsBySize: [CGFloat: (regular: NSFont, bold: NSFont)] = [:]
    private static let fontsLock = NSLock()

    /// The regular and bold system fonts of `size`.
    static func fonts(ofSize size: CGFloat) -> (regular: NSFont, bold: NSFont) {
        fontsLock.lock()
        defer { fontsLock.unlock() }
        if let fonts = fontsBySize[size] { return fonts }
        let fonts = (regular: NSFont.systemFont(ofSize: size), bold: NSFont.boldSystemFont(ofSize: size))
        fontsBySize[size] = fonts
        return fonts
    }


    /// The details under the preview: source, copies, times, size, sensitivity, truncation.
    public static func details(for item: ItemSummary) -> String {
        let date = { (ms: UInt64) in
            Date(timeIntervalSince1970: Double(ms) / 1000).formatted(date: .abbreviated, time: .shortened)
        }
        var lines: [String] = []
        if let name = sourceName(of: item) { lines.append("\(L10n.text(.copiedFrom)): \(name)") }
        lines.append("\(L10n.text(.copies)): \(item.copyCount)")
        lines.append("\(L10n.text(.firstCopied)): \(date(item.firstCopiedMs))")
        lines.append("\(L10n.text(.lastUsed)): \(date(item.lastUsedMs))")
        lines.append("\(L10n.text(.size)): \(PreviewFormatter.size(item.sizeBytes))")
        if let until = item.sensitiveUntilMs { lines.append("\(L10n.text(.sensitiveUntil)): \(date(until))") }
        if item.truncated { lines.append(L10n.text(.truncated)) }
        return lines.joined(separator: "\n")
    }

    /// The source shown for an item; Supercy's own screenshots and edits in the interface language.
    static func sourceName(of item: ItemSummary) -> String? {
        if item.sourceBundleId == screenshotSourceId() { return L10n.text(.sourceScreenshot) }
        if item.sourceBundleId == annotationSourceId() { return L10n.text(.sourceAnnotation) }
        return item.sourceName
    }
}
