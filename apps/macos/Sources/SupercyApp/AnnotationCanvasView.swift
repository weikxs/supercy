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
    /// Mosaic and blur pixels from the core, by shape id; dropped when an edit reaches them.
    var effects: [UInt64: CGImage] = [:]
    /// The document's shapes, read from the core once per change instead of on every draw.
    private var cachedShapes: [AnnotationShape]?
    var textEditor: NSTextView?
    /// The text shape being edited, or `nil` while typing a new one.
    var editingTextId: UInt64?
    var textOrigin = AnnotationPoint(x: 0, y: 0)

    static let margin: CGFloat = 16
    static let handleSide: CGFloat = 8
    /// Base-image pixels drawn beyond a dirty rectangle, so its edges are smoothed as in a full draw.
    static let baseOverdraw: CGFloat = 4
    /// View points around a gesture's box, for anti-aliasing and the 1-point frames.
    static let redrawMargin: CGFloat = 2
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

    /// Every shape, bottom first.
    var shapes: [AnnotationShape] {
        if let cachedShapes { return cachedShapes }
        let read = document.shapes()
        cachedShapes = read
        return read
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        // The image is fitted anew: keep an open text box over its place and at its scale.
        if let textEditor { styleTextEditor(textEditor) }
    }

    // MARK: Edits

    /// Applies `command`; returns the added shape's id. Failures leave the document as it was.
    @discardableResult
    func apply(_ command: AnnotationCommand) -> UInt64? {
        let before = shapes
        do {
            let id = try document.apply(command: command)
            documentChanged(from: before)
            return id
        } catch {
            NSSound.beep()
            return nil
        }
    }

    func undo() {
        finishTextEditing()
        let before = shapes
        if document.undo() { setSelection([]); documentChanged(from: before) }
    }

    func redo() {
        finishTextEditing()
        let before = shapes
        if document.redo() { setSelection([]); documentChanged(from: before) }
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
        setSelection(shapes.map(\.id))
    }

    /// After an edit, undo or redo: reads the shapes again and drops the effect pixels it reaches.
    func documentChanged(from before: [AnnotationShape]) {
        cachedShapes = nil
        let after = shapes
        let present = Set(after.map(\.id))
        if !effects.isEmpty {
            let stale = AnnotationEffects.stale(before: before, after: after) { [preview] shape in
                preview.drawnBox(shape.kind, style: shape.style)
            }
            effects = effects.filter { present.contains($0.key) && !stale.contains($0.key) }
        }
        selection = selection.filter { present.contains($0) }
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
