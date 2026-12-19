import AppKit

/// One row: icon or thumbnail, title, pin mark and shortcut hint.
final class HistoryCell: NSTableCellView {
    static let identifier = NSUserInterfaceItemIdentifier("HistoryCell")
    private let icon = NSImageView()
    private let title = NSTextField(labelWithString: "")
    private let hint = NSTextField(labelWithString: "")
    private var iconWidth: NSLayoutConstraint!
    private var iconHeight: NSLayoutConstraint!

    init() {
        super.init(frame: .zero)
        identifier = Self.identifier
        title.lineBreakMode = .byTruncatingTail
        hint.font = .monospacedSystemFont(ofSize: 11, weight: .regular)
        hint.textColor = .secondaryLabelColor
        icon.imageScaling = .scaleProportionallyDown
        for view in [icon, title, hint] {
            view.translatesAutoresizingMaskIntoConstraints = false
            addSubview(view)
        }
        iconWidth = icon.widthAnchor.constraint(equalToConstant: 16)
        iconHeight = icon.heightAnchor.constraint(equalToConstant: 16)
        title.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        NSLayoutConstraint.activate([
            iconWidth, iconHeight,
            icon.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 10),
            icon.centerYAnchor.constraint(equalTo: centerYAnchor),
            title.leadingAnchor.constraint(equalTo: icon.trailingAnchor, constant: 8),
            title.centerYAnchor.constraint(equalTo: centerYAnchor),
            hint.leadingAnchor.constraint(greaterThanOrEqualTo: title.trailingAnchor, constant: 6),
            hint.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -10),
            hint.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    func show(item: ItemSummary, index: Int, settings: Settings?, thumbnail: CGImage?, imageHeight: CGFloat,
              fontSize: CGFloat) {
        if let thumbnail {
            icon.image = NSImage(cgImage: thumbnail, size: .zero)
            iconHeight.constant = imageHeight
            iconWidth.constant = min(imageHeight * 3, imageHeight * CGFloat(thumbnail.width) / CGFloat(max(1, thumbnail.height)))
        } else {
            icon.image = NSImage(systemSymbolName: RowPresentation.symbol(item.kind),
                                 accessibilityDescription: RowPresentation.kindName(item.kind))
            icon.contentTintColor = .secondaryLabelColor
            iconHeight.constant = 16
            iconWidth.constant = 16
        }
        title.attributedStringValue = RowPresentation.title(for: item, showSpecialChars: settings?.showSpecialChars ?? false,
                                                           fontSize: fontSize,
                                                           maxLength: Int(settings?.titleLength ?? UInt32(RowPresentation.defaultTitleLength)))
        let pinned = item.pinned ? "📌 " : ""
        let locked = item.sensitiveUntilMs != nil ? "🔒 " : ""
        hint.stringValue = locked + pinned + RowPresentation.hint(for: item, index: index)
        setAccessibilityLabel(title.stringValue)
    }

    func show(snippet: Snippet, index: Int, fontSize: CGFloat) {
        icon.image = NSImage(systemSymbolName: "text.quote", accessibilityDescription: nil)
        icon.contentTintColor = .secondaryLabelColor
        iconHeight.constant = 16
        iconWidth.constant = 16
        title.attributedStringValue = NSAttributedString(
            string: SnippetShelf.title(of: snippet),
            attributes: [.font: RowPresentation.fonts(ofSize: fontSize).regular])
        hint.stringValue = RowPresentation.numberHint(index: index)
        setAccessibilityLabel(title.stringValue)
    }
}
