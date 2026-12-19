import CoreGraphics
import CoreText
import Foundation

/// A text item drawn as a card, for pinning it to the screen (FR-13.2): dark text on a pale
/// background, wrapped to a readable width.
public enum TextCard {
    /// Text size in points.
    static let fontSize: CGFloat = 14
    /// Widest card, in points.
    static let maxWidth: CGFloat = 480
    /// Tallest card, in points; longer texts are cut.
    static let maxHeight: CGFloat = 900
    /// Space around the text, in points.
    static let padding: CGFloat = 12
    /// Most characters drawn.
    static let maxCharacters = 4_000

    /// The card for `text` at `scale` pixels per point; `nil` for empty text.
    public static func image(for text: String, scale: CGFloat) -> CGImage? {
        let shown = String(text.prefix(maxCharacters)).trimmingCharacters(in: .whitespacesAndNewlines)
        guard !shown.isEmpty, scale > 0 else { return nil }
        let font = CTFontCreateUIFontForLanguage(.system, fontSize, nil) ?? CTFontCreateWithName("Helvetica" as CFString, fontSize, nil)
        let attributes: [NSAttributedString.Key: Any] = [
            NSAttributedString.Key(kCTFontAttributeName as String): font,
            NSAttributedString.Key(kCTForegroundColorAttributeName as String): CGColor(gray: 0.1, alpha: 1),
        ]
        let framesetter = CTFramesetterCreateWithAttributedString(NSAttributedString(string: shown, attributes: attributes))
        let limit = CGSize(width: maxWidth - 2 * padding, height: maxHeight - 2 * padding)
        let fitted = CTFramesetterSuggestFrameSizeWithConstraints(framesetter, CFRange(location: 0, length: 0), nil, limit, nil)
        let size = CGSize(width: ceil(min(fitted.width, limit.width)) + 2 * padding,
                          height: ceil(min(fitted.height, limit.height)) + 2 * padding)
        let pixels = (width: Int(size.width * scale), height: Int(size.height * scale))
        guard let space = CGColorSpace(name: CGColorSpace.sRGB),
              let context = CGContext(data: nil, width: pixels.width, height: pixels.height, bitsPerComponent: 8,
                                      bytesPerRow: 0, space: space,
                                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        context.scaleBy(x: scale, y: scale)
        context.setFillColor(CGColor(srgbRed: 1, green: 0.98, blue: 0.88, alpha: 1))
        context.fill(CGRect(origin: .zero, size: size))
        let box = CGRect(x: padding, y: padding, width: size.width - 2 * padding, height: size.height - 2 * padding)
        let frame = CTFramesetterCreateFrame(framesetter, CFRange(location: 0, length: 0), CGPath(rect: box, transform: nil), nil)
        CTFrameDraw(frame, context)
        return context.makeImage()
    }
}
