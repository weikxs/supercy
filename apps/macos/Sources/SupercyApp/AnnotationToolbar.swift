import AppKit

/// The editor's toolbar: tools, colours, line widths, text sizes, undo and redo, then the output
/// actions. Its controls send their actions to the editor.
final class AnnotationToolbar: NSVisualEffectView {
    private let tools: NSSegmentedControl
    private let colors: NSSegmentedControl
    private let widths: NSSegmentedControl
    private let sizes: NSPopUpButton
    private let undo: NSButton
    private let redo: NSButton
    /// Copy Text, Pin, Save and Copy.
    private let outputs: [NSButton]

    init(editor: AnnotationEditor) {
        tools = NSSegmentedControl(images: AnnotationTool.allCases.map { tool in
            NSImage(systemSymbolName: tool.symbolName, accessibilityDescription: AnnotationToolbar.toolTitle(tool)) ?? NSImage()
        }, trackingMode: .selectOne, target: editor, action: #selector(AnnotationEditor.toolChosen(_:)))
        for (index, tool) in AnnotationTool.allCases.enumerated() {
            tools.setToolTip(AnnotationToolbar.toolTitle(tool), forSegment: index)
        }
        colors = NSSegmentedControl(images: AnnotationPalette.colors.map(AnnotationToolbar.swatch), trackingMode: .selectOne,
                                    target: editor, action: #selector(AnnotationEditor.colorChosen(_:)))
        colors.setAccessibilityLabel(L10n.text(.color))
        widths = NSSegmentedControl(labels: AnnotationPalette.widths.map { "\(Int($0))" }, trackingMode: .selectOne,
                                    target: editor, action: #selector(AnnotationEditor.widthChosen(_:)))
        widths.toolTip = L10n.text(.lineWidth)
        sizes = NSPopUpButton(frame: .zero, pullsDown: false)
        sizes.addItems(withTitles: AnnotationPalette.fontSizes.map { "\(Int($0)) pt" })
        sizes.target = editor
        sizes.action = #selector(AnnotationEditor.sizeChosen(_:))
        sizes.toolTip = L10n.text(.textSize)
        let button = { (symbol: String, title: L10nKey, shortcut: String, action: Selector) in
            NSButton.symbol(symbol, title: title, shortcut: shortcut, target: editor, action: action)
        }
        undo = button("arrow.uturn.backward", .undo, "⌘Z", #selector(AnnotationEditor.undoClicked))
        redo = button("arrow.uturn.forward", .redo, "⇧⌘Z", #selector(AnnotationEditor.redoClicked))
        outputs = [
            button("text.viewfinder", .copyText, "⌘⇧C", #selector(AnnotationEditor.copyTextClicked)),
            button("pin", .pinToScreen, "⌥T", #selector(AnnotationEditor.pinClicked)),
            button("square.and.arrow.down", .save, "⌘S", #selector(AnnotationEditor.saveClicked)),
            button("doc.on.doc", .copy, "⌘C", #selector(AnnotationEditor.copyClicked)),
        ]
        super.init(frame: .zero)
        material = .titlebar
        layOut([tools, colors, widths, sizes, undo, redo, NSView()] + outputs)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    /// Shows the canvas's tool and palette, and whether there is an edit to undo or redo.
    func show(tool: AnnotationTool, palette: AnnotationPalette, canUndo: Bool, canRedo: Bool) {
        tools.selectedSegment = AnnotationTool.allCases.firstIndex(of: tool) ?? 0
        colors.selectedSegment = palette.colorIndex
        widths.selectedSegment = palette.widthIndex
        sizes.selectItem(at: palette.fontSizeIndex)
        undo.isEnabled = canUndo
        redo.isEnabled = canRedo
    }

    /// Turns the output actions on or off (off while an export runs).
    func setOutputsEnabled(_ enabled: Bool) {
        for button in outputs { button.isEnabled = enabled }
    }

    private func layOut(_ views: [NSView]) {
        let stack = NSStackView(views: views)
        stack.orientation = .horizontal
        stack.spacing = 8
        stack.edgeInsets = NSEdgeInsets(top: 6, left: 10, bottom: 6, right: 10)
        stack.setHuggingPriority(.defaultLow, for: .horizontal)
        stack.translatesAutoresizingMaskIntoConstraints = false
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: trailingAnchor),
            stack.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
    }

    private static func toolTitle(_ tool: AnnotationTool) -> String {
        "\(L10n.text(tool.titleKey)) (\(tool.key.uppercased()))"
    }

    /// A small round swatch of `color` for the colour buttons.
    private static func swatch(_ color: AnnotationColor) -> NSImage {
        NSImage(size: NSSize(width: 14, height: 14), flipped: false) { rect in
            color.nsColor.setFill()
            let circle = NSBezierPath(ovalIn: rect.insetBy(dx: 1, dy: 1))
            circle.fill()
            NSColor.separatorColor.setStroke()
            circle.stroke()
            return true
        }
    }
}
