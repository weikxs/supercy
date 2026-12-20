import AppKit
import Foundation

/// One type on one pasteboard item, with its data when it was read.
public struct PasteboardEntry: Equatable {
    public let type: String
    public let data: Data?

    public init(type: String, data: Data?) {
        self.type = type
        self.data = data
    }
}

/// One pasteboard item whose data is read only when asked for, so a source app renders only the
/// types that are actually used.
public protocol PasteboardItemReading: AnyObject {
    /// The item's types, in pasteboard order.
    var types: [String] { get }
    /// The data of `type`, or `nil` when it cannot be read (or the pasteboard changed since).
    func data(forType type: String) -> Data?
}

/// Read access to a pasteboard. The app uses the system pasteboard; tests and the isolated
/// mode use `InMemoryPasteboard`, so they never touch the user's clipboard.
public protocol PasteboardReading: AnyObject {
    /// Increases whenever the pasteboard's content changes.
    var changeCount: Int { get }
    /// The items, in pasteboard order, without reading any data yet.
    func items() -> [PasteboardItemReading]
    /// Every item with its types and data, in pasteboard order.
    func readItems() -> [[PasteboardEntry]]
}

extension PasteboardReading {
    public func readItems() -> [[PasteboardEntry]] {
        items().map { item in item.types.map { PasteboardEntry(type: $0, data: item.data(forType: $0)) } }
    }
}

/// Write access to a pasteboard.
public protocol PasteboardWriting: AnyObject {
    /// Replaces the pasteboard's content with `items`.
    func write(items: [[PasteboardEntry]])
    /// Replaces the pasteboard's content with `items` that stay on this Mac (never handed to
    /// Universal Clipboard).
    func writeLocalOnly(items: [[PasteboardEntry]])
}

extension PasteboardWriting {
    public func writeLocalOnly(items: [[PasteboardEntry]]) { write(items: items) }
}

/// A pasteboard in memory.
public final class InMemoryPasteboard: PasteboardReading, PasteboardWriting {
    public private(set) var changeCount = 0
    private var content: [[PasteboardEntry]] = []
    /// The last write was meant for this Mac only.
    public private(set) var isLocalOnly = false

    public init() {}

    public func items() -> [PasteboardItemReading] { content.map(InMemoryItem.init) }

    public func readItems() -> [[PasteboardEntry]] { content }

    public func write(items: [[PasteboardEntry]]) {
        content = items
        isLocalOnly = false
        changeCount += 1
    }

    public func writeLocalOnly(items: [[PasteboardEntry]]) {
        write(items: items)
        isLocalOnly = true
    }
}

/// An item of `InMemoryPasteboard`.
private final class InMemoryItem: PasteboardItemReading {
    private let entries: [PasteboardEntry]

    init(_ entries: [PasteboardEntry]) { self.entries = entries }

    var types: [String] { entries.map(\.type) }

    func data(forType type: String) -> Data? { entries.first { $0.type == type }?.data }
}

/// Pasteboard type names used by the shell.
public enum PasteboardType {
    public static let plainText = NSPasteboard.PasteboardType.string.rawValue
    public static let rtf = NSPasteboard.PasteboardType.rtf.rawValue
    public static let html = NSPasteboard.PasteboardType.html.rawValue
    public static let url = NSPasteboard.PasteboardType.URL.rawValue
    public static let fileURL = NSPasteboard.PasteboardType.fileURL.rawValue
    public static let png = NSPasteboard.PasteboardType.png.rawValue
    public static let tiff = NSPasteboard.PasteboardType.tiff.rawValue
    public static let jpeg = "public.jpeg"
    public static let gif = "com.compuserve.gif"
    public static let concealed = "org.nspasteboard.ConcealedType"
    public static let transient = "org.nspasteboard.TransientType"
}
