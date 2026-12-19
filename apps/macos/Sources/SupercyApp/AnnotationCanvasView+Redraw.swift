import AppKit

/// Redrawing only what a drag changes: the gesture's box before and after the mouse moved.
extension AnnotationCanvasView {
    /// Points at the end of a stroke whose drawing changes when one is added (the smoothed tail).
    private static let strokeTail = 4

    /// Marks for redrawing what the gesture changed since its area was `before`; the whole view
    /// when either area is unknown.
    func redrawGesture(from before: CGRect?) {
        guard let before, let after = gestureArea() else {
            needsDisplay = true
            return
        }
        let changed = before.union(after)
        if !changed.isNull, !changed.isEmpty { setNeedsDisplay(changed) }
    }

    /// The part of the view the gesture under way draws on, in view points: `.null` when it draws
    /// nothing, `nil` when that cannot be told (it then reaches the whole view).
    func gestureArea() -> CGRect? {
        guard let gesture else { return .null }
        switch gesture {
        case let .drag(start, current, constrain):
            return dragArea(from: start, to: current, constrain: constrain)
        case let .stroke(points):
            return strokeArea(points)
        case let .move(start, current):
            guard let bounds = document.selectionBounds(shapeIds: selection) else { return .null }
            let moved = cgRect(bounds).offsetBy(dx: CGFloat(current.x - start.x), dy: CGFloat(current.y - start.y))
            return viewArea(moved)
        case let .resize(id, handle, current):
            guard let shape = document.shape(id: id) else { return nil }
            let kind = AnnotationGesture.resized(shape.kind, handle: handle, to: current) ?? shape.kind
            return preview.drawnBox(kind, style: shape.style).map(viewArea)
        case let .band(start, current):
            return viewArea(cgRect(AnnotationGesture.box(from: start, to: current, square: false)))
        }
    }

    private func dragArea(from start: AnnotationPoint, to current: AnnotationPoint, constrain: Bool) -> CGRect? {
        if tool == .crop {
            // Without a box nothing is dimmed: the whole image changes when one comes or goes.
            guard let box = AnnotationGesture.cropBox(from: start, to: current, imageWidth: document.imageWidth(),
                                                      imageHeight: document.imageHeight()) else { return nil }
            return viewArea(cgRect(box))
        }
        guard let kind = AnnotationGesture.dragShape(tool, from: start, to: current, constrain: constrain,
                                                     strength: palette.width) else { return .null }
        return preview.drawnBox(kind, style: palette.style).map(viewArea)
    }

    private func strokeArea(_ points: [AnnotationPoint]) -> CGRect? {
        if tool == .eraser {
            let tail = Array(points.suffix(Self.strokeTail))
            guard let box = AnnotationHandles.box(of: .pen(points: tail)) else { return .null }
            let reach = CGFloat(Self.eraserRadius * document.imageScale())
            return viewArea(cgRect(box).insetBy(dx: -reach, dy: -reach))
        }
        let tail: AnnotationShapeKind
        switch AnnotationGesture.strokeShape(tool, points: points) {
        case let .pen(kept)?: tail = .pen(points: Array(kept.suffix(Self.strokeTail)))
        case let .highlighter(kept)?: tail = .highlighter(points: Array(kept.suffix(Self.strokeTail)))
        default: return .null
        }
        return preview.drawnBox(tail, style: palette.style).map(viewArea)
    }

    /// A box in image pixels as view points, with room for anti-aliasing.
    private func viewArea(_ box: CGRect) -> CGRect {
        viewport.viewRect(annotationRect(box)).insetBy(dx: -Self.redrawMargin, dy: -Self.redrawMargin)
    }
}
