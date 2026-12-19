import Foundation

/// The colours, line widths and text sizes the editor offers, and the choice in use.
public struct AnnotationPalette: Equatable {
    /// Red, orange, yellow, green, blue, purple, black, white.
    public static let colors: [AnnotationColor] = [
        AnnotationColor(r: 235, g: 64, b: 52, a: 255), AnnotationColor(r: 255, g: 149, b: 0, a: 255),
        AnnotationColor(r: 255, g: 221, b: 0, a: 255), AnnotationColor(r: 52, g: 199, b: 89, a: 255),
        AnnotationColor(r: 0, g: 122, b: 255, a: 255), AnnotationColor(r: 175, g: 82, b: 222, a: 255),
        AnnotationColor(r: 0, g: 0, b: 0, a: 255), AnnotationColor(r: 255, g: 255, b: 255, a: 255),
    ]
    /// Line widths in points; also the strength of mosaic and blur.
    public static let widths: [Float] = [2, 4, 8]
    /// Text sizes in points.
    public static let fontSizes: [Float] = [14, 20, 28, 40]

    public var colorIndex: Int
    public var widthIndex: Int
    public var fontSizeIndex: Int

    public init(colorIndex: Int = 0, widthIndex: Int = 1, fontSizeIndex: Int = 1) {
        self.colorIndex = Self.clamped(colorIndex, Self.colors.count)
        self.widthIndex = Self.clamped(widthIndex, Self.widths.count)
        self.fontSizeIndex = Self.clamped(fontSizeIndex, Self.fontSizes.count)
    }

    public var color: AnnotationColor { Self.colors[colorIndex] }
    public var width: Float { Self.widths[widthIndex] }
    public var fontSize: Float { Self.fontSizes[fontSizeIndex] }

    /// The style a new shape gets.
    public var style: AnnotationStyle { AnnotationStyle(color: color, strokeWidth: width, opacity: 1) }

    /// The palette choice of an existing shape's style (nearest colour and width), so
    /// selecting a shape shows what it uses.
    public func matching(_ style: AnnotationStyle) -> AnnotationPalette {
        var next = self
        if let index = Self.colors.firstIndex(of: AnnotationColor(r: style.color.r, g: style.color.g, b: style.color.b,
                                                                  a: 255)) {
            next.colorIndex = index
        }
        if let index = Self.widths.firstIndex(of: style.strokeWidth) { next.widthIndex = index }
        return next
    }

    private static func clamped(_ index: Int, _ count: Int) -> Int {
        min(max(index, 0), count - 1)
    }

    /// The last choice, for the next editor in this session (FR-11.10). Kept in memory only:
    /// nothing about the editor is written to disk.
    public static var remembered = AnnotationPalette()
}
