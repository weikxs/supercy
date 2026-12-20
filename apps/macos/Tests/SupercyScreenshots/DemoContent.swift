import AppKit
import XCTest

/// The demo data the README screenshots show: made up, never read from this Mac.
enum DemoContent {
    static let editor = SourceApp(bundleId: "com.example.editor", name: "Demo Editor")
    static let browser = SourceApp(bundleId: "com.example.browser", name: "Demo Browser")
    static let notes = SourceApp(bundleId: "com.example.notes", name: "Demo Notes")

    /// What is copied, oldest first, and from where.
    static let copies: [(text: String, source: SourceApp)] = [
        ("demo@example.com", editor),
        ("会议纪要：周五下午三点，评审 Supercy 的新版本。\n1. 截图与标注\n2. 拼音搜索\n3. 片段分组", notes),
        ("let greeting = \"Hello from Supercy\"\nprint(greeting)", editor),
        ("https://example.com/demo", browser),
        ("Hello from Supercy", notes),
    ]

    /// The copied text that is pinned.
    static let pinnedText = "demo@example.com"
    /// A search by the first letters of a Chinese phrase's pinyin (会议纪要).
    static let pinyinQuery = "hyjy"
    /// Text pinned to the screen as a card.
    static let cardText = "Hello from Supercy\nPinned text stays on top of every window."
    /// Rows shown in the history panel.
    static let visibleRows: UInt32 = 8

    /// A history with text, a link, an image, Chinese text and a pinned item, copied through the
    /// in-memory pasteboard as an app would copy them.
    static func fill(_ rig: Rig) throws {
        var settings = try rig.engine.settings()
        settings.visibleItems = visibleRows
        _ = try rig.engine.updateSettings(settings: settings)
        rig.controller.start()
        var step: UInt64 = 0
        func copy(_ entries: [PasteboardEntry], from source: SourceApp) {
            step += 1
            rig.clock.now = demoNow + step * 90_000
            rig.frontApp.app = source
            rig.pasteboard.write(items: [entries])
            rig.scheduler.fireRepeating()
        }
        for (offset, copied) in copies.enumerated() {
            copy([PasteboardEntry(type: PasteboardType.plainText, data: Data(copied.text.utf8))], from: copied.source)
            if offset == 2, let png = DemoImage.png(width: imageWidth, height: imageHeight) {
                copy([PasteboardEntry(type: PasteboardType.png, data: png)], from: browser)
            }
        }
        let items = try rig.engine.list(kind: nil, offset: 0, limit: 100)
        let pinned = try XCTUnwrap(items.first { $0.preview == pinnedText })
        try rig.engine.setPinned(id: pinned.id, pinned: true, nowMs: rig.clock.now)
    }

    /// The demo image's size in pixels, and its pixels per point.
    static let imageWidth = 1200
    static let imageHeight = 720
    static let imageScale: Float = 2

    /// A few shapes of each kind on the demo image (in its pixels).
    static var shapes: [AnnotationCommand] {
        let colors = AnnotationPalette.colors
        let style = { (color: Int, width: Float) in AnnotationStyle(color: colors[color], strokeWidth: width, opacity: 1) }
        let w = Float(imageWidth), h = Float(imageHeight)
        let point = { (x: Float, y: Float) in AnnotationPoint(x: x * w, y: y * h) }
        let rect = { (x: Float, y: Float, width: Float, height: Float) in
            AnnotationRect(x: x * w, y: y * h, width: width * w, height: height * h)
        }
        return [
            .add(kind: .rect(rect: rect(0.1, 0.17, 0.4, 0.3), filled: false), style: style(0, 4)),
            .add(kind: .arrow(from: point(0.8, 0.12), to: point(0.53, 0.25)), style: style(0, 4)),
            .add(kind: .step(center: point(0.1, 0.17), number: 1), style: style(4, 4)),
            .add(kind: .step(center: point(0.56, 0.62), number: 2), style: style(4, 4)),
            .add(kind: .text(origin: point(0.6, 0.58), text: "Hello from Supercy", fontSize: 20), style: style(0, 4)),
            .add(kind: .highlighter(points: [point(0.14, 0.72), point(0.44, 0.72)]), style: style(2, 8)),
            .add(kind: .ellipse(rect: rect(0.7, 0.7, 0.18, 0.14), filled: false), style: style(3, 4)),
            .add(kind: .mosaic(rect: rect(0.14, 0.52, 0.3, 0.08), block: 8), style: style(0, 4)),
        ]
    }
}

/// A made-up picture: a gradient with a window-like card, drawn in code.
enum DemoImage {
    static let sRGB = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()

    static func cgImage(width: Int, height: Int) -> CGImage? {
        guard let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                                      space: sRGB,
                                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        let w = CGFloat(width), h = CGFloat(height)
        let colors = [CGColor(red: 0.27, green: 0.45, blue: 0.95, alpha: 1), CGColor(red: 0.62, green: 0.35, blue: 0.9, alpha: 1),
                      CGColor(red: 0.98, green: 0.55, blue: 0.45, alpha: 1)] as CFArray
        if let gradient = CGGradient(colorsSpace: sRGB, colors: colors, locations: [0, 0.55, 1]) {
            context.drawLinearGradient(gradient, start: CGPoint(x: 0, y: h), end: CGPoint(x: w, y: 0), options: [])
        }
        // A card with a title bar, lines of "text" and a chart.
        let card = CGRect(x: w * 0.08, y: h * 0.12, width: w * 0.84, height: h * 0.76)
        context.setFillColor(CGColor(gray: 1, alpha: 0.92))
        context.addPath(CGPath(roundedRect: card, cornerWidth: 18, cornerHeight: 18, transform: nil))
        context.fillPath()
        context.setFillColor(CGColor(gray: 0.9, alpha: 1))
        context.fill(CGRect(x: card.minX, y: card.maxY - 44, width: card.width, height: 26))
        for (index, color) in [(0, CGColor(red: 1, green: 0.37, blue: 0.34, alpha: 1)), (1, CGColor(red: 1, green: 0.74, blue: 0.18, alpha: 1)),
                               (2, CGColor(red: 0.16, green: 0.79, blue: 0.25, alpha: 1))] {
            context.setFillColor(color)
            context.fillEllipse(in: CGRect(x: card.minX + 18 + CGFloat(index) * 22, y: card.maxY - 30, width: 13, height: 13))
        }
        context.setFillColor(CGColor(gray: 0.78, alpha: 1))
        for line in 0..<6 {
            let length = [0.34, 0.3, 0.36, 0.22, 0.32, 0.26][line]
            context.fill(CGRect(x: card.minX + 40, y: card.maxY - 90 - CGFloat(line) * 34, width: card.width * length, height: 12))
        }
        let bars: [CGFloat] = [0.35, 0.6, 0.45, 0.8, 0.55, 0.7]
        for (index, value) in bars.enumerated() {
            context.setFillColor(CGColor(red: 0.27, green: 0.45, blue: 0.95, alpha: 0.35 + 0.1 * CGFloat(index)))
            context.fill(CGRect(x: card.midX + 40 + CGFloat(index) * 42, y: card.minY + 40, width: 28, height: card.height * 0.5 * value))
        }
        return context.makeImage()
    }

    static func png(width: Int, height: Int) -> Data? {
        cgImage(width: width, height: height).flatMap(CaptureImage.png)
    }
}
