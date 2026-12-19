import AppKit

/// What the canvas asks of the editor around it.
protocol AnnotationCanvasDelegate: AnyObject {
    /// The document changed (an edit, undo or redo): refresh the toolbar.
    func canvasDidChange(_ canvas: AnnotationCanvasView)
    /// The selection changed: show its style in the toolbar.
    func canvasSelectionDidChange(_ canvas: AnnotationCanvasView)
}

/// The editor's drawing surface. It shows the screenshot and the document's shapes (drawn by
/// `AnnotationPreview` with the core's constants; mosaic and blur pixels come from the core),
/// and turns mouse gestures into commands. The core decides what every edit means (ADR-10).
final class AnnotationCanvasView: NSView, NSTextViewDelegate {
    let document: AnnotationDocument
    let base: CGImage
    let preview: AnnotationPreview
    let font: AnnotationFont?
    weak var delegate: AnnotationCanvasDelegate?

    var tool: AnnotationTool = .rect {
        didSet {
            finishTextEditing()
            if tool != .select { setSelection([]) }
            window?.invalidateCursorRects(for: self)
        }
    }
    var palette = AnnotationPalette.remembered

    var selection: [UInt64] = []
    var gesture: Gesture?
    /// Mosaic and blur pixels from the core, by shape id; dropped after every edit.
    var effects: [UInt64: CGImage] = [:]
    var textEditor: NSTextView?
    /// The text shape being edited, or `nil` while typing a new one.
    var editingTextId: UInt64?
    var textOrigin = AnnotationPoint(x: 0, y: 0)

    static let margin: CGFloat = 16
    static let handleSide: CGFloat = 8
    /// Eraser radius in points.
    static let eraserRadius: Float = 8
    /// Arrow-key nudges, in image pixels (⇧ for the large one).
    static let nudge: Float = 1, largeNudge: Float = 10

    enum Gesture {
        case drag(start: AnnotationPoint, current: AnnotationPoint, constrain: Bool)
        case stroke(points: [AnnotationPoint])
        case move(start: AnnotationPoint, current: AnnotationPoint)
        case resize(id: UInt64, handle: ResizeHandle, current: AnnotationPoint)
        case band(start: AnnotationPoint, current: AnnotationPoint)
    }

    init(document: AnnotationDocument, base: CGImage, font: AnnotationFont?) {
        self.document = document
        self.base = base
        self.font = font
        let constants = annotationStyleConstants()
        preview = AnnotationPreview(constants: constants, scale: document.imageScale(), font: font)
        super.init(frame: .zero)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    var viewport: AnnotationViewport {
        AnnotationViewport(imagePixels: CGSize(width: base.width, height: base.height),
                           imageScale: CGFloat(document.imageScale()), bounds: bounds.size, margin: Self.margin)
    }

    /// Image pixels per view point, for tolerances given in view points.
    var pixelsPerPoint: Float { Float(1 / viewport.displayScale) }

    // MARK: Edits

    /// Applies `command`; returns the added shape's id. Failures leave the document as it was.
    @discardableResult
    func apply(_ command: AnnotationCommand) -> UInt64? {
        do {
            let id = try document.apply(command: command)
            documentChanged()
            return id
        } catch {
            NSSound.beep()
            return nil
        }
    }

    func undo() {
        finishTextEditing()
        if document.undo() { setSelection([]); documentChanged() }
    }

    func redo() {
        finishTextEditing()
        if document.redo() { setSelection([]); documentChanged() }
    }

    /// Applies the palette to the selection (when there is one) and remembers it.
    func paletteChanged() {
        AnnotationPalette.remembered = palette
        if !selection.isEmpty { apply(.restyle(ids: selection, style: palette.style)) }
        if let textEditor { styleTextEditor(textEditor) }
    }

    func deleteSelection() {
        guard !selection.isEmpty else { return }
        apply(.delete(ids: selection))
        setSelection([])
    }

    func clearSelection() {
        setSelection([])
    }

    func selectAll() {
        tool = .select
        setSelection(document.shapes().map(\.id))
    }

    func documentChanged() {
        effects = [:]
        selection = selection.filter { document.shape(id: $0) != nil }
        needsDisplay = true
        delegate?.canvasDidChange(self)
    }

    func setSelection(_ ids: [UInt64]) {
        selection = ids
        if ids.count == 1, let shape = document.shape(id: ids[0]) { palette = palette.matching(shape.style) }
        needsDisplay = true
        delegate?.canvasSelectionDidChange(self)
    }
}
