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
/// PNG (macOS images are often uncompressed TIFF, many times larger).
public struct SnapshotReader {
    /// Data larger than this is not read into the snapshot; only its size is passed on.
    public static let maxEntryBytes = 16 * 1024 * 1024
    /// Longer side of the thumbnail stored with an image item, in pixels (40 pt rows at 2×).
    public static let thumbnailPixels = 160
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

    /// The change with type names only (and the few markers whose meaning is in their data), for
    /// a copy the core drops on its types alone: no content is read.
    public func typesOnly(_ change: PasteboardChange) -> ClipboardSnapshot {
        let entries = zip(change.items, change.types).flatMap { item, types in
            types.map { type in
                Self.clipEntry(PasteboardEntry(type: type, data: CaptureTypes.isDataMarker(type) ? item.data(forType: type) : nil))
            }
        }
        return ClipboardSnapshot(entries: entries, frontApp: change.frontApp, capturedAtMs: change.capturedAtMs)
    }

    /// The change with the data the core can use (see `CaptureTypes.wanted`), TIFF turned into
    /// PNG and the thumbnail made; `nil` when the pasteboard changed meanwhile (a newer change
    /// wins). Slow for large content: call it off the main thread.
    public func read(_ change: PasteboardChange) -> ClipboardSnapshot? {
        let wanted = CaptureTypes.wanted(change.types)
        let items = zip(change.items, zip(change.types, wanted)).map { item, typesAndWanted in
            zip(typesAndWanted.0, typesAndWanted.1).map { type, isWanted in
                PasteboardEntry(type: type, data: isWanted ? item.data(forType: type) : nil)
            }
        }
        guard pasteboard.changeCount == change.changeCount else { return nil }
        return Self.snapshot(of: items, frontApp: change.frontApp, at: change.capturedAtMs)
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
              let small = ThumbnailCache.decode(image, maxPixels: thumbnailPixels)
        else { return nil }
        return CaptureImage.png(small)
    }

    static func pngData(fromTIFF tiff: Data) -> Data? {
        guard let image = NSBitmapImageRep(data: tiff) else { return nil }
        return image.representation(using: .png, properties: [:])
    }
}
