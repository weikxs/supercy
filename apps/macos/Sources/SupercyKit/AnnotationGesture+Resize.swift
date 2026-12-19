import Foundation

/// Resizing a shape by one of its handles.
extension AnnotationGesture {
    /// The live preview of a shape while one of its handles is dragged (the core applies the
    /// real resize on release); `nil` for shapes that are not resized this way.
    public static func resized(_ kind: AnnotationShapeKind, handle: ResizeHandle,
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

    static func resizedBox(_ r: AnnotationRect, _ handle: ResizeHandle, _ p: AnnotationPoint) -> AnnotationRect {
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
        return box(from: AnnotationPoint(x: left, y: top), to: AnnotationPoint(x: right, y: bottom),
                                     square: false)
    }
}
