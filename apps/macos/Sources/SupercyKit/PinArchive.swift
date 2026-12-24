import CoreGraphics
import Foundation

/// Pins in the form kept across restarts (FR-13.10): each pin's image as PNG, where it was, its
/// pixels per point, zoom and opacity. The core stores the archive encrypted, only while the
/// setting is on.
public enum PinArchive {
    public struct Pin: Codable, Equatable {
        public var png: Data
        /// The window frame in AppKit screen coordinates.
        public var x, y, width, height: Double
        public var scale: Double
        public var zoom: Double
        public var opacity: Double

        public init(png: Data, frame: CGRect, scale: CGFloat, zoom: CGFloat, opacity: CGFloat) {
            self.png = png
            x = frame.minX
            y = frame.minY
            width = frame.width
            height = frame.height
            self.scale = scale
            self.zoom = zoom
            self.opacity = opacity
        }

        public var frame: CGRect { CGRect(x: x, y: y, width: width, height: height) }

        /// The decoded image, or `nil` when the data is not an image.
        public var image: CGImage? {
            CaptureImage.decode(png)
        }
    }

    /// Bumped when the layout changes; other versions are ignored rather than misread.
    static let version = 1

    private struct Archive: Codable {
        var version: Int
        var pins: [Pin]
    }

    public static func encode(_ pins: [Pin]) -> Data? {
        try? PropertyListEncoder().encode(Archive(version: version, pins: pins))
    }

    /// The pins in `data`; none when it is damaged or from another version.
    public static func decode(_ data: Data) -> [Pin] {
        guard let archive = try? PropertyListDecoder().decode(Archive.self, from: data),
              archive.version == version else { return [] }
        return archive.pins.filter { $0.width > 0 && $0.height > 0 && $0.scale > 0 }
    }
}

/// Numbers saves that can finish out of order (an archive encoded off the main thread): only
/// the one started last is kept.
public struct SaveGeneration {
    private var current: UInt64 = 0

    public init() {}

    /// Starts a save; returns its number.
    public mutating func next() -> UInt64 {
        current &+= 1
        return current
    }

    /// Whether the save numbered `generation` is the one started last.
    public func isLatest(_ generation: UInt64) -> Bool {
        generation == current
    }
}
