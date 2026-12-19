import CoreGraphics
import Foundation
import ImageIO

/// Image work on captured screenshots, with Core Graphics only.
public enum CaptureImage {
    /// The pixels `rect` of `image` copied into their own memory. `CGImage.cropping(to:)` alone
    /// would keep the whole screenshot alive behind the small crop; this copy lets it go.
    public static func crop(_ image: CGImage, to rect: CGRect) -> CGImage? {
        guard let part = image.cropping(to: rect) else { return nil }
        return copy(part, width: part.width, height: part.height)
    }

    /// `image` redrawn at `width` × `height` pixels in new memory.
    public static func copy(_ image: CGImage, width: Int, height: Int) -> CGImage? {
        guard width > 0, height > 0 else { return nil }
        let space = image.colorSpace.flatMap { $0.supportsOutput ? $0 : nil } ?? CGColorSpace(name: CGColorSpace.sRGB)
        guard let space, let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
                                                 bytesPerRow: 0, space: space,
                                                 bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { return nil }
        context.interpolationQuality = .high
        context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        return context.makeImage()
    }

    /// `image` made smaller, if needed, to at most `maxWidth` × `maxHeight` pixels (aspect kept);
    /// the same image when it already fits.
    public static func fitting(_ image: CGImage, maxWidth: Int, maxHeight: Int) -> CGImage? {
        guard image.width > maxWidth || image.height > maxHeight else { return image }
        let factor = min(Double(maxWidth) / Double(image.width), Double(maxHeight) / Double(image.height))
        let width = max(1, Int((Double(image.width) * factor).rounded()))
        let height = max(1, Int((Double(image.height) * factor).rounded()))
        return copy(image, width: width, height: height)
    }

    /// `image` turned by `quarterTurns` × 90°, clockwise for positive values, in new memory.
    public static func rotated(_ image: CGImage, quarterTurns: Int) -> CGImage? {
        let turns = ((quarterTurns % 4) + 4) % 4
        guard turns != 0 else { return image }
        let swapped = turns % 2 == 1
        let width = swapped ? image.height : image.width
        let height = swapped ? image.width : image.height
        let space = image.colorSpace.flatMap { $0.supportsOutput ? $0 : nil } ?? CGColorSpace(name: CGColorSpace.sRGB)
        guard let space, let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
                                                 bytesPerRow: 0, space: space,
                                                 bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { return nil }
        // Core Graphics turns counter-clockwise for positive angles (y is up).
        context.translateBy(x: CGFloat(width) / 2, y: CGFloat(height) / 2)
        context.rotate(by: -CGFloat(turns) * .pi / 2)
        context.draw(image, in: CGRect(x: -CGFloat(image.width) / 2, y: -CGFloat(image.height) / 2,
                                       width: CGFloat(image.width), height: CGFloat(image.height)))
        return context.makeImage()
    }

    /// The colour of pixel (`x`, `y`) (from the top-left), converted to sRGB.
    public static func color(of image: CGImage, x: Int, y: Int) -> PixelColor? {
        guard x >= 0, y >= 0, x < image.width, y < image.height,
              let pixel = image.cropping(to: CGRect(x: x, y: y, width: 1, height: 1)),
              let space = CGColorSpace(name: CGColorSpace.sRGB) else { return nil }
        var bytes = [UInt8](repeating: 0, count: 4)
        let drawn = bytes.withUnsafeMutableBytes { buffer -> Bool in
            guard let context = CGContext(data: buffer.baseAddress, width: 1, height: 1, bitsPerComponent: 8,
                                          bytesPerRow: 4, space: space,
                                          bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue) else { return false }
            context.draw(pixel, in: CGRect(x: 0, y: 0, width: 1, height: 1))
            return true
        }
        return drawn ? PixelColor(red: bytes[0], green: bytes[1], blue: bytes[2]) : nil
    }

    /// PNG data of `image`.
    public static func png(_ image: CGImage) -> Data? {
        let data = NSMutableData()
        guard let destination = CGImageDestinationCreateWithData(data, "public.png" as CFString, 1, nil) else { return nil }
        CGImageDestinationAddImage(destination, image, nil)
        return CGImageDestinationFinalize(destination) ? data as Data : nil
    }

    /// The first image in encoded `data` (PNG, JPEG, GIF, TIFF…); `nil` when it is not one.
    public static func decode(_ data: Data) -> CGImage? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        return CGImageSourceCreateImageAtIndex(source, 0, nil)
    }

    /// `data` as PNG: as it is when it already is, else decoded and encoded again.
    public static func asPNG(_ data: Data) -> Data? {
        if data.starts(with: pngSignature) { return data }
        return decode(data).flatMap(png)
    }

    private static let pngSignature: [UInt8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]
}
