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
    private let base: CGImage
    private let preview: AnnotationPreview
    private let font: AnnotationFont?
    private let constants: AnnotationStyleConstants
    weak var delegate: AnnotationCanvasDelegate?

    var tool: AnnotationTool = .rect {
        didSet {
            finishTextEditing()
            if tool != .select { setSelection([]) }
            window?.invalidateCursorRects(for: self)
        }
    }
    var palette = AnnotationPalette.remembered

    private(set) var selection: [UInt64] = []
    private var gesture: Gesture?
    /// Mosaic and blur pixels from the core, by shape id; dropped after every edit.
    private var effects: [UInt64: CGImage] = [:]
    private var textEditor: NSTextView?
    /// The text shape being edited, or `nil` while typing a new one.
    private var editingTextId: UInt64?
    private var textOrigin = AnnotationPoint(x: 0, y: 0)

    private static let margin: CGFloat = 16
    private static let handleSide: CGFloat = 8
    /// Eraser radius in points.
    private static let eraserRadius: Float = 8
    /// Arrow-key nudges, in image pixels (⇧ for the large one).
    private static let nudge: Float = 1, largeNudge: Float = 10

    private enum Gesture {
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
        self.constants = constants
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
    private var pixelsPerPoint: Float { Float(1 / viewport.displayScale) }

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

    private func documentChanged() {
        effects = [:]
        selection = selection.filter { document.shape(id: $0) != nil }
        needsDisplay = true
        delegate?.canvasDidChange(self)
    }

    private func setSelection(_ ids: [UInt64]) {
        selection = ids
        if ids.count == 1, let shape = document.shape(id: ids[0]) { palette = palette.matching(shape.style) }
        needsDisplay = true
        delegate?.canvasSelectionDidChange(self)
    }

    // MARK: Drawing

    override func draw(_ dirtyRect: NSRect) {
        guard let context = NSGraphicsContext.current?.cgContext else { return }
        NSColor.windowBackgroundColor.setFill()
        dirtyRect.fill()
        let port = viewport
        context.saveGState()
        context.translateBy(x: port.origin.x, y: port.origin.y)
        context.scaleBy(x: port.displayScale, y: port.displayScale)
        drawImage(base, in: CGRect(x: 0, y: 0, width: base.width, height: base.height), context: context)
        drawShapes(context)
        drawGesture(context)
        context.restoreGState()
        drawCrop(context, viewport: port)
        drawSelection(context, viewport: port)
    }

    /// Draws `image` upright into `rect` of the flipped context.
    private func drawImage(_ image: CGImage, in rect: CGRect, context: CGContext) {
        context.saveGState()
        context.translateBy(x: rect.minX, y: rect.maxY)
        context.scaleBy(x: 1, y: -1)
        context.interpolationQuality = .high
        context.draw(image, in: CGRect(origin: .zero, size: rect.size))
        context.restoreGState()
    }

    private func drawShapes(_ context: CGContext) {
        let moving: (dx: Float, dy: Float)? = {
            guard case let .move(start, current)? = gesture else { return nil }
            return (current.x - start.x, current.y - start.y)
        }()
        for shape in document.shapes() {
            if shape.id == editingTextId { continue }
            let offset = selection.contains(shape.id) ? moving : nil
            context.saveGState()
            if let offset { context.translateBy(x: CGFloat(offset.dx), y: CGFloat(offset.dy)) }
            switch shape.kind {
            case let .mosaic(rect, _), let .blur(rect, _):
                if offset == nil, let pixels = effect(for: shape.id, rect: rect) {
                    drawImage(pixels.image, in: pixels.rect, context: context)
                } else {
                    drawEffectOutline(rect, context: context)
                }
            default:
                if case let .resize(id, handle, current)? = gesture, id == shape.id,
                   let resized = Self.resized(shape.kind, handle: handle, to: current) {
                    preview.draw(resized, style: shape.style, in: context)
                } else {
                    preview.draw(shape.kind, style: shape.style, in: context)
                }
            }
            context.restoreGState()
        }
    }

    /// The core's pixels for a mosaic or blur area (the composite there), cached until the next edit.
    private func effect(for id: UInt64, rect: AnnotationRect) -> (image: CGImage, rect: CGRect)? {
        let clipped = cgRect(rect).integral.intersection(CGRect(x: 0, y: 0, width: base.width, height: base.height))
        guard !clipped.isEmpty else { return nil }
        if let cached = effects[id] { return (cached, clipped) }
        guard let region = try? document.renderRegion(region: annotationRect(clipped)),
              let image = Self.image(region) else { return nil }
        effects[id] = image
        return (image, CGRect(x: CGFloat(region.x), y: CGFloat(region.y), width: CGFloat(region.width),
                              height: CGFloat(region.height)))
    }

    private static func image(_ region: RenderedRegion) -> CGImage? {
        guard let provider = CGDataProvider(data: region.rgba as CFData),
              let space = CGColorSpace(name: CGColorSpace.sRGB) else { return nil }
        return CGImage(width: Int(region.width), height: Int(region.height), bitsPerComponent: 8, bitsPerPixel: 32,
                       bytesPerRow: Int(region.width) * 4, space: space,
                       bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.last.rawValue), provider: provider,
                       decode: nil, shouldInterpolate: false, intent: .defaultIntent)
    }

    private func drawEffectOutline(_ rect: AnnotationRect, context: CGContext) {
        context.setStrokeColor(NSColor.secondaryLabelColor.cgColor)
        context.setLineWidth(1 / viewport.displayScale)
        context.setLineDash(phase: 0, lengths: [4 / viewport.displayScale, 4 / viewport.displayScale])
        context.stroke(cgRect(rect))
    }

    private func drawGesture(_ context: CGContext) {
        switch gesture {
        case let .drag(start, current, constrain)?:
            if tool == .crop {
                return
            }
            guard let kind = AnnotationGesture.dragShape(tool, from: start, to: current, constrain: constrain,
                                                         strength: palette.width) else { return }
            switch kind {
            case let .mosaic(rect, _), let .blur(rect, _): drawEffectOutline(rect, context: context)
            default: preview.draw(kind, style: palette.style, in: context)
            }
        case let .stroke(points)?:
            if tool == .eraser {
                context.setStrokeColor(NSColor.systemGray.withAlphaComponent(0.5).cgColor)
                context.setLineWidth(CGFloat(Self.eraserRadius * document.imageScale() * 2))
                context.setLineCap(.round)
                context.addPath(AnnotationPreview.smoothPath(points))
                context.strokePath()
            } else if let kind = AnnotationGesture.strokeShape(tool, points: points) {
                preview.draw(kind, style: palette.style, in: context)
            }
        default:
            break
        }
    }

    /// Dims what the crop box leaves out (or the box being dragged with the crop tool).
    private func drawCrop(_ context: CGContext, viewport port: AnnotationViewport) {
        var box = document.crop()
        if case let .drag(start, current, _)? = gesture, tool == .crop {
            box = AnnotationGesture.cropBox(from: start, to: current, imageWidth: document.imageWidth(),
                                            imageHeight: document.imageHeight())
        }
        guard let box else { return }
        let kept = port.viewRect(box)
        context.saveGState()
        context.addRect(port.imageRect)
        context.addRect(kept)
        context.setFillColor(NSColor.black.withAlphaComponent(0.5).cgColor)
        context.fillPath(using: .evenOdd)
        context.setStrokeColor(NSColor.white.cgColor)
        context.setLineWidth(1)
        context.stroke(kept.insetBy(dx: 0.5, dy: 0.5))
        context.restoreGState()
    }

    private func drawSelection(_ context: CGContext, viewport port: AnnotationViewport) {
        context.saveGState()
        defer { context.restoreGState() }
        context.setLineWidth(1)
        if case let .band(start, current)? = gesture {
            let rect = port.viewRect(AnnotationGesture.box(from: start, to: current, square: false))
            context.setFillColor(NSColor.controlAccentColor.withAlphaComponent(0.12).cgColor)
            context.fill(rect)
            context.setStrokeColor(NSColor.controlAccentColor.cgColor)
            context.stroke(rect)
        }
        guard !selection.isEmpty, case .none = gesture,
              let bounds = document.selectionBounds(shapeIds: selection) else { return }
        context.setStrokeColor(NSColor.controlAccentColor.cgColor)
        context.setLineDash(phase: 0, lengths: [4, 3])
        context.stroke(port.viewRect(bounds).insetBy(dx: -3, dy: -3))
        context.setLineDash(phase: 0, lengths: [])
        guard selection.count == 1, let shape = document.shape(id: selection[0]) else { return }
        for (_, point) in AnnotationHandles.handles(of: shape.kind) {
            let center = port.viewPoint(point)
            let side = Self.handleSide
            let square = CGRect(x: center.x - side / 2, y: center.y - side / 2, width: side, height: side)
            context.setFillColor(NSColor.white.cgColor)
            context.fill(square)
            context.setStrokeColor(NSColor.controlAccentColor.cgColor)
            context.stroke(square)
        }
    }

    /// The live preview of a shape while one of its handles is dragged (the core applies the
    /// real resize on release).
    private static func resized(_ kind: AnnotationShapeKind, handle: ResizeHandle,
                                to point: AnnotationPoint) -> AnnotationShapeKind? {
        switch (kind, handle) {
        case let (.line(_, to), .start): return .line(from: point, to: to)
        case let (.line(from, _), .end): return .line(from: from, to: point)
        case let (.arrow(_, to), .start): return .arrow(from: point, to: to)
        case let (.arrow(from, _), .end): return .arrow(from: from, to: point)
        case let (.rect(rect, filled), _): return .rect(rect: resizedBox(rect, handle, point), filled: filled)
        case let (.ellipse(rect, filled), _): return .ellipse(rect: resizedBox(rect, handle, point), filled: filled)
        default: return nil
        }
    }

    private static func resizedBox(_ r: AnnotationRect, _ handle: ResizeHandle, _ p: AnnotationPoint) -> AnnotationRect {
        var left = r.x, top = r.y, right = r.x + r.width, bottom = r.y + r.height
        switch handle {
        case .topLeft: left = p.x; top = p.y
        case .top: top = p.y
        case .topRight: right = p.x; top = p.y
        case .right: right = p.x
        case .bottomRight: right = p.x; bottom = p.y
        case .bottom: bottom = p.y
        case .bottomLeft: left = p.x; bottom = p.y
        case .left: left = p.x
        case .start, .end: break
        }
        return AnnotationGesture.box(from: AnnotationPoint(x: left, y: top), to: AnnotationPoint(x: right, y: bottom),
                                     square: false)
    }

    // MARK: Mouse

    override func resetCursorRects() {
        addCursorRect(viewport.imageRect, cursor: tool == .select ? .arrow : (tool == .text ? .iBeam : .crosshair))
    }

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        let point = viewport.imagePoint(convert(event.locationInWindow, from: nil))
        if textEditor != nil {
            finishTextEditing()
            if tool == .text { return }
        }
        switch tool {
        case .select: selectDown(at: point, event: event)
        case .pen, .highlighter, .eraser: gesture = .stroke(points: [point])
        case .text: beginText(at: point, editing: document.hitTest(point: point).flatMap(textShape))
        case .step:
            apply(.add(kind: .step(center: point, number: document.nextStepNumber()), style: palette.style))
        default:
            gesture = .drag(start: point, current: point, constrain: event.modifierFlags.contains(.shift))
        }
        needsDisplay = true
    }

    private func selectDown(at point: AnnotationPoint, event: NSEvent) {
        let tolerance = Float(Self.handleSide) * pixelsPerPoint
        if selection.count == 1, let shape = document.shape(id: selection[0]),
           let handle = AnnotationHandles.handle(at: point, of: shape.kind, tolerance: tolerance) {
            gesture = .resize(id: shape.id, handle: handle, current: point)
            return
        }
        guard let hit = document.hitTest(point: point) else {
            if !event.modifierFlags.contains(.shift) { setSelection([]) }
            gesture = .band(start: point, current: point)
            return
        }
        if event.clickCount == 2, let text = textShape(hit) {
            beginText(at: point, editing: text)
            return
        }
        if event.modifierFlags.contains(.shift) {
            setSelection(selection.contains(hit) ? selection.filter { $0 != hit } : selection + [hit])
        } else if !selection.contains(hit) {
            setSelection([hit])
        }
        gesture = .move(start: point, current: point)
    }

    override func mouseDragged(with event: NSEvent) {
        let point = viewport.imagePoint(convert(event.locationInWindow, from: nil))
        let constrain = event.modifierFlags.contains(.shift)
        switch gesture {
        case let .drag(start, _, _)?: gesture = .drag(start: start, current: point, constrain: constrain)
        case let .stroke(points)?: gesture = .stroke(points: points + [point])
        case let .move(start, _)?: gesture = .move(start: start, current: point)
        case let .resize(id, handle, _)?: gesture = .resize(id: id, handle: handle, current: point)
        case let .band(start, _)?: gesture = .band(start: start, current: point)
        case .none: return
        }
        needsDisplay = true
    }

    override func mouseUp(with event: NSEvent) {
        let ended = gesture
        gesture = nil
        defer { needsDisplay = true }
        switch ended {
        case let .drag(start, current, constrain)?:
            if tool == .crop {
                if let box = AnnotationGesture.cropBox(from: start, to: current, imageWidth: document.imageWidth(),
                                                       imageHeight: document.imageHeight()) {
                    apply(.crop(rect: box))
                }
            } else if let kind = AnnotationGesture.dragShape(tool, from: start, to: current, constrain: constrain,
                                                             strength: palette.width) {
                apply(.add(kind: kind, style: palette.style))
            }
        case let .stroke(points)?:
            if tool == .eraser {
                apply(.erase(path: AnnotationGesture.simplified(points), radius: Self.eraserRadius))
            } else if let kind = AnnotationGesture.strokeShape(tool, points: points) {
                apply(.add(kind: kind, style: palette.style))
            }
        case let .move(start, current)?:
            let dx = current.x - start.x, dy = current.y - start.y
            if !selection.isEmpty, dx != 0 || dy != 0 { apply(.move(ids: selection, dx: dx, dy: dy)) }
        case let .resize(id, handle, current)?:
            apply(.resize(id: id, handle: handle, to: current))
        case let .band(start, current)?:
            let area = AnnotationGesture.box(from: start, to: current, square: false)
            if area.width > 0 || area.height > 0 {
                let found = document.shapesIn(area: area)
                setSelection(event.modifierFlags.contains(.shift) ? Array(Set(selection + found)) : found)
            }
        case .none:
            break
        }
    }

    // MARK: Keys

    override func keyDown(with event: NSEvent) {
        let flags = event.modifierFlags.intersection([.command, .option, .shift, .control])
        switch (event.keyCode, flags) {
        case (51, []), (117, []): deleteSelection() // ⌫, ⌦
        case (123, _), (124, _), (125, _), (126, _): nudgeSelection(event.keyCode, large: flags.contains(.shift))
        default:
            if flags.isEmpty, let key = event.charactersIgnoringModifiers,
               let picked = AnnotationTool.tool(forKey: key) {
                tool = picked
                delegate?.canvasSelectionDidChange(self)
            } else {
                super.keyDown(with: event)
            }
        }
    }

    private func nudgeSelection(_ keyCode: UInt16, large: Bool) {
        guard !selection.isEmpty else { return }
        let step = large ? Self.largeNudge : Self.nudge
        let delta: (dx: Float, dy: Float)
        switch keyCode {
        case 123: delta = (-step, 0)
        case 124: delta = (step, 0)
        case 125: delta = (0, step)
        default: delta = (0, -step)
        }
        apply(.move(ids: selection, dx: delta.dx, dy: delta.dy))
    }

    // MARK: Text

    private func textShape(_ id: UInt64) -> AnnotationShape? {
        guard let shape = document.shape(id: id), case .text = shape.kind else { return nil }
        return shape
    }

    /// Opens a text box at `point`, or over an existing text shape to change it.
    private func beginText(at point: AnnotationPoint, editing shape: AnnotationShape?) {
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

    private func styleTextEditor(_ editor: NSTextView) {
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
