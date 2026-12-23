import AppKit
import Foundation
import ImageIO

/// The application in front, for "copied from" and the ignore lists.
public protocol FrontAppProviding {
    func frontApp() -> SourceApp?
}

/// What was on the pasteboard at a change, before any data is read: the items with their type
/// names, the app in front and the time. Taken on the main thread.
public struct PasteboardChange {
    /// The pasteboard's change count when the change was taken.
    public let changeCount: Int
    let items: [PasteboardItemReading]
    /// The type names of each item.
    public let types: [[String]]
    public let frontApp: SourceApp?
    public let capturedAtMs: UInt64
}

/// Turns the pasteboard into a `ClipboardSnapshot` for the core. All decisions (markers,
/// ignore lists, limits) are the core's; the reader only reads, caps sizes and converts TIFF to
/// PNG (macOS images are often uncompressed TIFF, many times larger; the core's capture plan allows
/// for that conversion). What to read comes from the core's capture plan.
public struct SnapshotReader {
    /// Data larger than this is not read into the snapshot; only its size is passed on.
    public static let maxEntryBytes = 16 * 1024 * 1024
    /// Longer side of the thumbnail stored with an image item, in pixels (40 pt rows at 2×).
    public static let thumbnailPixels = 160
    /// Largest image side, in pixels, the reader decodes (to turn TIFF into PNG or make the
    /// thumbnail); the same bounds as the largest image the core's editor opens. A small
    /// compressed image can claim far more pixels than it holds bytes, so its size is read from
    /// its header first and a larger image is passed on undecoded.
    public static let maxDecodedSide = 16_384
    /// Largest image the reader decodes, in pixels (see `maxDecodedSide`).
    public static let maxDecodedPixels = 48_000_000
    static let imageTypes: Set<String> = [PasteboardType.png, PasteboardType.tiff, PasteboardType.jpeg, PasteboardType.gif]

    private let pasteboard: PasteboardReading
    private let frontApp: FrontAppProviding

    public init(pasteboard: PasteboardReading, frontApp: FrontAppProviding) {
        self.pasteboard = pasteboard
        self.frontApp = frontApp
    }

    /// The pasteboard's content now, every type with its data, as copied from the front app (or
    /// from `source` when given). For content Supercy made itself.
    public func snapshot(at nowMs: UInt64, source: SourceApp? = nil) -> ClipboardSnapshot {
        Self.snapshot(of: pasteboard.readItems(), frontApp: source ?? frontApp.frontApp(), at: nowMs)
    }

    /// The item types, the front app and the time of the current content, without reading data.
    public func change(at nowMs: UInt64) -> PasteboardChange {
        let changeCount = pasteboard.changeCount
        let items = pasteboard.items()
        return PasteboardChange(changeCount: changeCount, items: items, types: items.map(\.types),
                                frontApp: frontApp.frontApp(), capturedAtMs: nowMs)
    }

    /// The change with its type names and only the data `wanted` (the core's capture plan) asks
    /// for, for a copy the core drops on its types alone: then only the few markers whose meaning
    /// is in their data are read.
    public func typesOnly(_ change: PasteboardChange, wanted: [[Bool]]) -> ClipboardSnapshot {
        let entries = Self.entries(of: change, wanted: wanted).flatMap { $0.map(Self.clipEntry) }
        return ClipboardSnapshot(entries: entries, frontApp: change.frontApp, capturedAtMs: change.capturedAtMs)
    }

    /// The change with the data the core uses (`wanted`, from the core's capture plan) and the
    /// thumbnail's source, TIFF turned into PNG and the thumbnail made; `nil` when the pasteboard
    /// changed meanwhile (a newer change wins). Slow for large content: call it off the main thread.
    public func read(_ change: PasteboardChange, wanted: [[Bool]]) -> ClipboardSnapshot? {
        let items = Self.entries(of: change, wanted: Self.addingThumbnailSource(to: wanted, types: change.types))
        guard pasteboard.changeCount == change.changeCount else { return nil }
        return Self.snapshot(of: items, frontApp: change.frontApp, at: change.capturedAtMs)
    }

    /// Every type of the change, with its data read where `wanted` says so.
    private static func entries(of change: PasteboardChange, wanted: [[Bool]]) -> [[PasteboardEntry]] {
        zip(change.items, change.types).enumerated().map { index, itemAndTypes in
            let (item, types) = itemAndTypes
            let wantedTypes = index < wanted.count ? wanted[index] : []
            return types.enumerated().map { position, type in
                let isWanted = position < wantedTypes.count && wantedTypes[position]
                return PasteboardEntry(type: type, data: isWanted ? item.data(forType: type) : nil)
            }
        }
    }

    /// `wanted` plus the image types of the first item carrying one of `imageTypes`: the
    /// thumbnail is the shell's own (made here, from the first such entry), so the core's plan
    /// does not cover it. That item is usually the one whose image the core keeps.
    static func addingThumbnailSource(to wanted: [[Bool]], types: [[String]]) -> [[Bool]] {
        guard let thumbnailItem = types.firstIndex(where: { $0.contains(where: imageTypes.contains) }) else {
            return wanted
        }
        return wanted.enumerated().map { index, wantedTypes in
            guard index == thumbnailItem, index < types.count else { return wantedTypes }
            return zip(wantedTypes, types[index]).map { isWanted, type in isWanted || imageTypes.contains(type) }
        }
    }

    static func snapshot(of items: [[PasteboardEntry]], frontApp: SourceApp?, at nowMs: UInt64) -> ClipboardSnapshot {
        var all = items.flatMap { item in clipEntries(of: item) }
        if let thumbnail = thumbnail(of: all) {
            all.append(ClipEntry(typeId: thumbnailType(), data: thumbnail, size: UInt64(thumbnail.count)))
        }
        return ClipboardSnapshot(entries: all, frontApp: frontApp, capturedAtMs: nowMs)
    }

    private static func clipEntries(of item: [PasteboardEntry]) -> [ClipEntry] {
        var entries = item.map(clipEntry)
        let types = Set(item.map(\.type))
        if types.contains(PasteboardType.tiff), !types.contains(PasteboardType.png),
           let tiff = item.first(where: { $0.type == PasteboardType.tiff })?.data,
           tiff.count <= maxEntryBytes,
           let png = pngData(fromTIFF: tiff) {
            entries.removeAll { $0.typeId == PasteboardType.tiff }
            entries.append(clipEntry(PasteboardEntry(type: PasteboardType.png, data: png)))
        }
        return entries
    }

    private static func clipEntry(_ entry: PasteboardEntry) -> ClipEntry {
        guard let data = entry.data else {
            return ClipEntry(typeId: entry.type, data: nil, size: 0)
        }
        if data.count > maxEntryBytes {
            return ClipEntry(typeId: entry.type, data: nil, size: UInt64(data.count))
        }
        return ClipEntry(typeId: entry.type, data: data, size: UInt64(data.count))
    }

    /// A small PNG of the first image, made once now so the history never decodes the full image.
    static func thumbnail(of entries: [ClipEntry]) -> Data? {
        guard let image = entries.first(where: { imageTypes.contains($0.typeId) })?.data,
              isDecodable(image),
              let small = ThumbnailCache.decode(image, maxPixels: thumbnailPixels)
        else { return nil }
        return CaptureImage.png(small)
    }

    static func pngData(fromTIFF tiff: Data) -> Data? {
        guard isDecodable(tiff), let image = NSBitmapImageRep(data: tiff) else { return nil }
        return image.representation(using: .png, properties: [:])
    }

    /// Whether the image in `data` is small enough to decode, read from its header without
    /// decoding it; `false` when its size cannot be read.
    static func isDecodable(_ data: Data) -> Bool {
        let options = [kCGImageSourceShouldCache: false] as CFDictionary
        guard let source = CGImageSourceCreateWithData(data as CFData, options),
              let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, options) as? [CFString: Any],
              let width = (properties[kCGImagePropertyPixelWidth] as? NSNumber)?.intValue,
              let height = (properties[kCGImagePropertyPixelHeight] as? NSNumber)?.intValue
        else { return false }
        return isDecodable(width: width, height: height)
    }

    /// Whether an image of `width` × `height` pixels is within the decoding bounds.
    static func isDecodable(width: Int, height: Int) -> Bool {
        let sides = 1...maxDecodedSide
        guard sides.contains(width), sides.contains(height) else { return false }
        return width * height <= maxDecodedPixels
    }
}
