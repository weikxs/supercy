import CoreGraphics
import Foundation

/// The grips of a selected shape, for resizing.
public enum AnnotationHandles {
    /// The grips of `kind` in image pixels: the ends of a line or arrow, the corners and edges of
    /// the box of other shapes; none for text and step markers (they move but do not resize).
    public static func handles(of kind: AnnotationShapeKind) -> [(ResizeHandle, AnnotationPoint)] {
        switch kind {
        case let .line(from, to), let .arrow(from, to):
            return [(.start, from), (.end, to)]
        case .text, .step:
            return []
        default:
            guard let box = box(of: kind) else { return [] }
            return boxHandles(box)
        }
    }

    /// The handle within `tolerance` pixels of `point`, if any.
    public static func handle(at point: AnnotationPoint, of kind: AnnotationShapeKind,
                              tolerance: Float) -> ResizeHandle? {
        handles(of: kind).first { AnnotationGesture.distance($0.1, point) <= tolerance }?.0
    }

    /// The geometric box of a shape (its points, without the stroke).
    static func box(of kind: AnnotationShapeKind) -> AnnotationRect? {
        switch kind {
        case let .rect(rect, _), let .ellipse(rect, _), let .mosaic(rect, _), let .blur(rect, _):
            return rect
        case let .pen(points), let .highlighter(points):
            guard let first = points.first else { return nil }
            var left = first.x, top = first.y, right = first.x, bottom = first.y
            for point in points {
                left = min(left, point.x)
                top = min(top, point.y)
                right = max(right, point.x)
                bottom = max(bottom, point.y)
            }
            return AnnotationRect(x: left, y: top, width: right - left, height: bottom - top)
        case let .line(from, to), let .arrow(from, to):
            return AnnotationGesture.box(from: from, to: to, square: false)
        case .text, .step:
            return nil
        }
    }

    private static func boxHandles(_ r: AnnotationRect) -> [(ResizeHandle, AnnotationPoint)] {
        let left = r.x, top = r.y, right = r.x + r.width, bottom = r.y + r.height
        let midX = left + r.width / 2, midY = top + r.height / 2
        return [
            (.topLeft, AnnotationPoint(x: left, y: top)), (.top, AnnotationPoint(x: midX, y: top)),
            (.topRight, AnnotationPoint(x: right, y: top)), (.right, AnnotationPoint(x: right, y: midY)),
            (.bottomRight, AnnotationPoint(x: right, y: bottom)), (.bottom, AnnotationPoint(x: midX, y: bottom)),
            (.bottomLeft, AnnotationPoint(x: left, y: bottom)), (.left, AnnotationPoint(x: left, y: midY)),
        ]
    }
}
