import AppKit
import ApplicationServices
import Carbon.HIToolbox
import ServiceManagement

/// The user's real pasteboard. Only the app target can reach it; tests cannot.
final class SystemPasteboard: PasteboardReading, PasteboardWriting {
    private let pasteboard = NSPasteboard.general

    var changeCount: Int { pasteboard.changeCount }

    /// The items without their data: a type's data is read (and, when the source app promised
    /// it lazily, rendered) only when asked for.
    func items() -> [PasteboardItemReading] {
        (pasteboard.pasteboardItems ?? []).map(SystemPasteboardItem.init)
    }

    func write(items: [[PasteboardEntry]]) {
        pasteboard.clearContents()
        pasteboard.writeObjects(items.map(NSPasteboardItem.init(entries:)))
    }

    func writeLocalOnly(items: [[PasteboardEntry]]) {
        // Clears the pasteboard like clearContents, and keeps the new content off other devices.
        pasteboard.prepareForNewContents(with: .currentHostOnly)
        pasteboard.writeObjects(items.map(NSPasteboardItem.init(entries:)))
    }
}

/// One item of the system pasteboard. Its data can be read off the main thread; once the
/// pasteboard changed, it reads nothing.
private final class SystemPasteboardItem: PasteboardItemReading {
    private let item: NSPasteboardItem
    let types: [String]

    init(_ item: NSPasteboardItem) {
        self.item = item
        types = item.types.map(\.rawValue)
    }

    func data(forType type: String) -> Data? {
        item.data(forType: NSPasteboard.PasteboardType(type))
    }
}
