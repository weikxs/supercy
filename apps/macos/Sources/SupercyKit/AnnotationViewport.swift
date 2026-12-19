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
