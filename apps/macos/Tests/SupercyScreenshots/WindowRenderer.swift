import AppKit

/// Draws a window's views into a bitmap, the way AppKit prints them: no screen capture, so no
/// Screen Recording permission, and nothing else on the screen can appear in it.
enum WindowRenderer {
    /// Pixels per point of the files, whatever the screen of the machine running this has.
    static let scale: CGFloat = 2

    /// The window with its title bar (the frame view draws both), as PNG.
    static func framePNG(of window: NSWindow) -> Data? {
        guard let frame = window.contentView?.superview else { return nil }
        return render(frame, background: nil).flatMap(CaptureImage.png)
    }

    /// The window's content on the window background colour of its appearance, as PNG.
    static func contentPNG(of window: NSWindow) -> Data? {
        guard let content = window.contentView else { return nil }
        let background = resolved(.windowBackgroundColor, in: window.effectiveAppearance)
        return render(content, background: background).flatMap(CaptureImage.png)
    }

    /// The window's layers as Core Animation composes them (for views that show a layer's
    /// contents, such as a pin), as PNG.
    static func layerPNG(of window: NSWindow) -> Data? {
        guard let view = window.contentView, let layer = view.layer,
              let context = makeContext(for: view.bounds.size) else { return nil }
        context.scaleBy(x: scale, y: scale)
        layer.render(in: context)
        return context.makeImage().flatMap(CaptureImage.png)
    }

    /// Lets layout, Combine deliveries and pending drawing happen.
    static func settle(_ seconds: TimeInterval = 0.5) {
        RunLoop.main.run(until: Date(timeIntervalSinceNow: seconds))
    }

    private static func render(_ view: NSView, background: CGColor?) -> CGImage? {
        view.layoutSubtreeIfNeeded()
        view.displayIfNeeded()
        let size = view.bounds.size
        guard size.width > 0, size.height > 0,
              let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(size.width * scale),
                                         pixelsHigh: Int(size.height * scale), bitsPerSample: 8, samplesPerPixel: 4,
                                         hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
                                         bytesPerRow: 0, bitsPerPixel: 0) else { return nil }
        rep.size = size
        view.cacheDisplay(in: view.bounds, to: rep)
        guard let drawn = rep.cgImage else { return nil }
        guard let background, let context = makeContext(for: size) else { return drawn }
        let all = CGRect(x: 0, y: 0, width: drawn.width, height: drawn.height)
        context.setFillColor(background)
        context.fill(all)
        context.draw(drawn, in: all)
        return context.makeImage()
    }

    private static func makeContext(for size: CGSize) -> CGContext? {
        CGContext(data: nil, width: Int(size.width * scale), height: Int(size.height * scale), bitsPerComponent: 8,
                  bytesPerRow: 0, space: DemoImage.sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
    }

    private static func resolved(_ color: NSColor, in appearance: NSAppearance) -> CGColor {
        var cgColor = color.cgColor
        appearance.performAsCurrentDrawingAppearance { cgColor = color.cgColor }
        return cgColor
    }
}
