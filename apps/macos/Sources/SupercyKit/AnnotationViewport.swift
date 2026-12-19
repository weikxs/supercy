import CoreGraphics
import Foundation

/// Where the image sits in the editor's canvas: fitted into the view, never above 100 %
/// (one image point per screen point), centred. The canvas is flipped (y down), like the image.
public struct AnnotationViewport: Equatable {
    /// View points per image pixel.
    public let displayScale: CGFloat
    /// The image's top-left corner in the view.
    public let origin: CGPoint
    /// The image's size in pixels.
    public let imagePixels: CGSize

    /// Fits `imagePixels` (at `imageScale` pixels per point) into `bounds`, leaving `margin`.
    public init(imagePixels: CGSize, imageScale: CGFloat, bounds: CGSize, margin: CGFloat) {
        self.imagePixels = imagePixels
        let natural = 1 / max(imageScale, 0.01)
        let room = CGSize(width: max(bounds.width - 2 * margin, 1), height: max(bounds.height - 2 * margin, 1))
        let fit = min(room.width / max(imagePixels.width, 1), room.height / max(imagePixels.height, 1))
        displayScale = min(natural, fit)
        origin = CGPoint(x: ((bounds.width - imagePixels.width * displayScale) / 2).rounded(),
                         y: ((bounds.height - imagePixels.height * displayScale) / 2).rounded())
    }

    /// The image pixel under a view point.
    public func imagePoint(_ point: CGPoint) -> AnnotationPoint {
        AnnotationPoint(x: Float((point.x - origin.x) / displayScale), y: Float((point.y - origin.y) / displayScale))
    }

    /// The view point of an image pixel.
    public func viewPoint(_ point: AnnotationPoint) -> CGPoint {
        CGPoint(x: origin.x + CGFloat(point.x) * displayScale, y: origin.y + CGFloat(point.y) * displayScale)
    }

    /// A rectangle in image pixels, in view points.
    public func viewRect(_ rect: AnnotationRect) -> CGRect {
        CGRect(x: origin.x + CGFloat(rect.x) * displayScale, y: origin.y + CGFloat(rect.y) * displayScale,
               width: CGFloat(rect.width) * displayScale, height: CGFloat(rect.height) * displayScale)
    }

    /// The whole image, in view points.
    public var imageRect: CGRect {
        CGRect(origin: origin, size: CGSize(width: imagePixels.width * displayScale,
                                            height: imagePixels.height * displayScale))
    }
}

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
