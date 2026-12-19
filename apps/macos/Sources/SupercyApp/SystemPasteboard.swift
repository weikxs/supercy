import AppKit
import ApplicationServices
import Carbon.HIToolbox
import ServiceManagement

/// The user's real pasteboard. Only the app target can reach it; tests cannot.
final class SystemPasteboard: PasteboardReading, PasteboardWriting {
    private let pasteboard = NSPasteboard.general

    var changeCount: Int { pasteboard.changeCount }

    func readItems() -> [[PasteboardEntry]] {
        (pasteboard.pasteboardItems ?? []).map { item in
            item.types.map { PasteboardEntry(type: $0.rawValue, data: item.data(forType: $0)) }
        }
    }

    func write(items: [[PasteboardEntry]]) {
        pasteboard.clearContents()
        pasteboard.writeObjects(items.map(NSPasteboardItem.init(entries:)))
    }
}
