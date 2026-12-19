import AppKit

/// Typing a text shape in place.
extension AnnotationCanvasView {
    // MARK: Text

    func textShape(_ id: UInt64) -> AnnotationShape? {
        guard let shape = document.shape(id: id), case .text = shape.kind else { return nil }
        return shape
    }

    /// Opens a text box at `point`, or over an existing text shape to change it.
    func beginText(at point: AnnotationPoint, editing shape: AnnotationShape?) {
        let editor = NSTextView()
        editor.delegate = self
        editor.isRichText = false
        editor.drawsBackground = false
        editor.isHorizontallyResizable = true
        editor.isVerticallyResizable = true
        editor.textContainer?.widthTracksTextView = false
        editor.textContainer?.containerSize = NSSize(width: CGFloat.greatestFiniteMagnitude,
                                                     height: CGFloat.greatestFiniteMagnitude)
        editor.textContainerInset = .zero
        editor.textContainer?.lineFragmentPadding = 0
        if let shape, case let .text(origin, text, fontSize) = shape.kind {
            editingTextId = shape.id
            textOrigin = origin
            palette = palette.matching(shape.style)
            if let index = AnnotationPalette.fontSizes.firstIndex(of: fontSize) { palette.fontSizeIndex = index }
            editor.string = text
            delegate?.canvasSelectionDidChange(self)
        } else {
            editingTextId = nil
            textOrigin = point
        }
        styleTextEditor(editor)
        addSubview(editor)
        textEditor = editor
        window?.makeFirstResponder(editor)
        needsDisplay = true
    }

    func styleTextEditor(_ editor: NSTextView) {
        let size = CGFloat(palette.fontSize * document.imageScale()) * viewport.displayScale
        let displayFont = font.map { NSFont(name: $0.postScriptName, size: size) } ?? nil
        editor.font = displayFont ?? NSFont.systemFont(ofSize: size)
        let color = palette.color
        editor.textColor = NSColor(srgbRed: CGFloat(color.r) / 255, green: CGFloat(color.g) / 255,
                                   blue: CGFloat(color.b) / 255, alpha: 1)
        editor.insertionPointColor = editor.textColor ?? .labelColor
        let origin = viewport.viewPoint(textOrigin)
        editor.frame = NSRect(x: origin.x, y: origin.y, width: max(editor.frame.width, size * 4), height: size * 1.4)
        editor.sizeToFit()
    }

    func textDidChange(_ notification: Notification) {
        textEditor?.sizeToFit()
    }

    func textView(_ textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        if selector == #selector(cancelOperation(_:)) {
            finishTextEditing()
            window?.makeFirstResponder(self)
            return true
        }
        return false
    }

    /// Ends text editing, adding, changing or (when emptied) deleting the text shape.
    func finishTextEditing() {
        guard let editor = textEditor else { return }
        textEditor = nil
        let text = editor.string.trimmingCharacters(in: .whitespacesAndNewlines)
        editor.removeFromSuperview()
        let editing = editingTextId
        editingTextId = nil
        if let editing {
            if text.isEmpty {
                apply(.delete(ids: [editing]))
            } else {
                apply(.editText(id: editing, text: text, fontSize: palette.fontSize))
                if document.shape(id: editing)?.style != palette.style {
                    apply(.restyle(ids: [editing], style: palette.style))
                }
            }
        } else if !text.isEmpty {
            apply(.add(kind: .text(origin: textOrigin, text: text, fontSize: palette.fontSize), style: palette.style))
        }
        needsDisplay = true
    }

    var isEditingText: Bool { textEditor != nil }
}
