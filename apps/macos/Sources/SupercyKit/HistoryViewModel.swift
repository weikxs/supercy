import Combine
import CoreGraphics
import Foundation

/// The history list's state: query, results, selection and the actions on them. Keyboard
/// handling in the view maps keys to these methods.
public final class HistoryViewModel: ObservableObject {
    @Published public var query = "" { didSet { refresh() } }
    @Published public internal(set) var items: [ItemSummary] = []
    @Published public var selectedIndex = 0
    /// Where a ⇧↑/⇧↓ selection started; the rows from it to `selectedIndex` are selected.
    @Published public internal(set) var selectionAnchor: Int?
    /// Why the query is not a valid regular expression (regex mode), if it is not.
    @Published public private(set) var queryProblem: String?
    /// What is listed: the history or a snippet group (FR-9.5).
    @Published public internal(set) var source: PanelSource = .history
    /// The listed snippets, when `source` is a group.
    @Published public internal(set) var snippetRows: [Snippet] = []
    /// The snippet groups; read only once the panel needs them.
    public private(set) lazy var shelf = SnippetShelf(engine: controller.engine)

    let controller: ClipboardController
    /// Rows fetched at a time: the list fetches more while scrolling, a search shows the best
    /// `pageSize` matches. Keeps the work (and memory) of opening the panel small.
    public static let pageSize: UInt32 = 200
    /// Whether the plain list has more rows than fetched so far.
    public private(set) var hasMore = false

    /// Called when the panel should close (after choosing an item).
    public var onClose: (() -> Void)?
    /// Called when pasting needs the Accessibility permission.
    public var onNeedsAccessibility: (() -> Void)?
    /// Called when the user asks for the settings (⌘,).
    public var onOpenSettings: (() -> Void)?
    /// Called with an image item's encoded image to show it on screen (⌥T); `nil` when
    /// screenshots and pins are not available.
    public var onPinImage: ((Data) -> Void)?
    /// Called with a text item's text to show it on screen as a card (⌥T, FR-13.2); `nil` when
    /// pins are not available.
    public var onPinText: ((String) -> Void)?
    /// Called with a web link to open in the browser (⌘O, FR-9.9).
    public var onOpenURL: ((URL) -> Void)?
    /// Called with an image item's encoded image to copy the text in it (⌘⇧C); `nil` when
    /// text recognition is not available.
    public var onCopyText: ((Data) -> Void)?
    /// Called with an image item's encoded image to open it in the editor (⌘E); `nil` when the
    /// editor is not available.
    public var onAnnotateImage: ((Data) -> Void)?
    /// Called with a text item and its text to edit it before pasting (⌘E, FR-9.6); `nil`
    /// where editing is not available.
    public var onEditText: ((ItemSummary, String) -> Void)?
    /// Called with a text to add to a snippet group; the view asks which one (⌘D).
    public var onAddToSnippets: ((String) -> Void)?
    /// Called to edit a snippet in the panel, or with `nil` to write a new one (⌘E, ⌘N).
    public var onEditSnippet: ((Snippet?) -> Void)?

    public init(controller: ClipboardController) {
        self.controller = controller
        refresh()
    }

    public var settings: Settings? { try? controller.engine.settings() }

    public var selected: ItemSummary? {
        items.indices.contains(selectedIndex) ? items[selectedIndex] : nil
    }

    /// Reloads the list for the current query, keeping the selection in range.
    public func refresh() {
        cachedPayload = nil
        let engine = controller.engine
        let mode = settings?.searchMode ?? .fuzzy
        queryProblem = queryError(query: query, mode: mode)
        let trimmed = query.trimmingCharacters(in: .whitespaces)
        if case let .group(group) = source {
            hasMore = false
            items = []
            snippetRows = shelf.snippets(in: group, query: trimmed, mode: mode)
            selectedIndex = snippetRows.isEmpty ? 0 : min(selectedIndex, snippetRows.count - 1)
            selectionAnchor = nil
            return
        }
        snippetRows = []
        if trimmed.isEmpty {
            let page = (try? engine.list(kind: nil, offset: 0, limit: Self.pageSize)) ?? []
            hasMore = page.count == Int(Self.pageSize)
            items = page
        } else {
            hasMore = false
            items = (try? engine.search(query: trimmed, mode: mode, kind: nil, limit: Self.pageSize)) ?? []
        }
        selectedIndex = items.isEmpty ? 0 : min(selectedIndex, items.count - 1)
        selectionAnchor = nil
    }

    /// The selected rows: one, or the range made with ⇧↑/⇧↓.
    public var selectedRows: ClosedRange<Int> {
        guard let anchor = selectionAnchor, items.indices.contains(anchor) else { return selectedIndex...selectedIndex }
        return min(anchor, selectedIndex)...max(anchor, selectedIndex)
    }

    /// ⇧↑/⇧↓: grows or shrinks the selection by one row.
    public func extendSelection(by offset: Int) {
        guard source == .history, !items.isEmpty else { return }
        let anchor = selectionAnchor ?? selectedIndex
        if selectedIndex + offset >= items.count - 1 { loadMore() }
        selectedIndex = max(0, min(items.count - 1, selectedIndex + offset))
        selectionAnchor = anchor
    }

    /// The texts of the selected rows joined with new lines, in list order (FR-9.7); images are
    /// left out. `nil` when fewer than two rows have text.
    public var mergedSelection: String? {
        let texts = selectedRows.compactMap { row -> String? in
            guard items.indices.contains(row), items[row].kind != .image else { return nil }
            return PasteboardWriter.plainTextOf(payload(of: items[row]))
        }
        return texts.count >= 2 ? texts.joined(separator: "\n") : nil
    }

    /// Pastes (or copies) the selected rows merged into one text; false when there is nothing to merge.
    @discardableResult
    public func mergeSelected(copyOnly: Bool) -> Bool {
        guard let text = mergedSelection else { return false }
        useEditedText(text, keepAsNewItem: false, copyOnly: copyOnly)
        return true
    }

    /// Fetches the next page of the plain list (called when scrolling near the end).
    public func loadMore() {
        guard source == .history, hasMore, query.trimmingCharacters(in: .whitespaces).isEmpty else { return }
        let page = (try? controller.engine.list(kind: nil, offset: UInt32(items.count), limit: Self.pageSize)) ?? []
        hasMore = page.count == Int(Self.pageSize)
        if !page.isEmpty { items += page }
    }

    public func moveSelection(by offset: Int) {
        selectionAnchor = nil
        guard rowCount > 0 else { return }
        if selectedIndex + offset >= rowCount - 1 { loadMore() }
        selectedIndex = max(0, min(rowCount - 1, selectedIndex + offset))
    }

    /// ⌘1–⌘9: the n-th visible item (1-based).
    public func select(number: Int) -> ItemSummary? {
        let index = number - 1
        guard items.indices.contains(index) else { return nil }
        selectedIndex = index
        return items[index]
    }

    /// The id of the pinned item with letter `key`, selecting its row when it is listed. Pins
    /// further down than the loaded rows, or outside a search's results, are found too.
    public func select(pinKey key: String) -> String? {
        let key = key.lowercased()
        if let index = items.firstIndex(where: { $0.pinned && $0.pinKey == key }) {
            selectedIndex = index
            return items[index].id
        }
        return (try? controller.engine.itemForPinKey(key: key)) ?? nil
    }

    /// Chooses the selected item: copy, and paste unless `copyOnly`.
    @discardableResult
    public func chooseSelected(plainText: Bool? = nil, copyOnly: Bool = false) -> ChooseResult {
        guard let item = selected else { return .failed("nothing selected") }
        return choose(item, plainText: plainText, copyOnly: copyOnly)
    }

    @discardableResult
    public func choose(_ item: ItemSummary, plainText: Bool? = nil, copyOnly: Bool = false) -> ChooseResult {
        choose(id: item.id, plainText: plainText, copyOnly: copyOnly)
    }

    @discardableResult
    func choose(id: String, plainText: Bool? = nil, copyOnly: Bool = false) -> ChooseResult {
        let plain = plainText ?? settings?.pastePlainByDefault ?? false
        let paste = shouldPaste(copyOnly: copyOnly)
        onClose?()
        return finish(controller.choose(id: id, plainText: plain, paste: paste))
    }

    /// Whether choosing pastes: unless only copying was asked for, or automatic pasting is off.
    private func shouldPaste(copyOnly: Bool) -> Bool {
        !copyOnly && (settings?.pasteAutomatically ?? true)
    }

    /// Asks for the Accessibility permission when pasting needed it.
    private func finish(_ result: ChooseResult) -> ChooseResult {
        if result == .needsAccessibility { onNeedsAccessibility?() }
        return result
    }

    /// Pins or unpins the selected item; the selection follows it into or out of the pinned rows.
    public func togglePinSelected(nowMs: UInt64) {
        guard let item = selected else { return }
        try? controller.engine.setPinned(id: item.id, pinned: !item.pinned, nowMs: nowMs)
        refresh()
        selectedIndex = items.firstIndex { $0.id == item.id } ?? selectedIndex
    }

    /// Rows of the pinned items when they can be rearranged: in the plain list, not in search
    /// results (pinned items are listed together, in their own order).
    public var pinnedRows: ClosedRange<Int>? {
        guard query.trimmingCharacters(in: .whitespaces).isEmpty,
              let first = items.firstIndex(where: \.pinned),
              let last = items.lastIndex(where: \.pinned) else { return nil }
        return first...last
    }

    /// Moves the pinned item at `fromRow` to the gap above `toRow` (one past the last pinned row
    /// means last), as a drop between rows does. Returns whether it moved.
    @discardableResult
    public func movePin(fromRow: Int, toRow: Int, nowMs: UInt64) -> Bool {
        guard let rows = pinnedRows, rows.contains(fromRow),
              (rows.lowerBound...rows.upperBound + 1).contains(toRow) else { return false }
        let item = items[fromRow]
        // The place among the pinned items once the moved one is taken out.
        let place = (toRow > fromRow ? toRow - 1 : toRow) - rows.lowerBound
        guard (try? controller.engine.movePin(id: item.id, toIndex: UInt32(place), nowMs: nowMs)) != nil else {
            return false
        }
        refresh()
        selectedIndex = items.firstIndex { $0.id == item.id } ?? selectedIndex
        return true
    }

    /// Moves the selected pinned item one place up (`-1`) or down (`1`) among the pinned items.
    public func moveSelectedPin(by offset: Int, nowMs: UInt64) {
        guard let rows = pinnedRows, rows.contains(selectedIndex), rows.contains(selectedIndex + offset) else { return }
        movePin(fromRow: selectedIndex, toRow: selectedIndex + (offset > 0 ? offset + 1 : offset), nowMs: nowMs)
    }

    /// Pins the selected item to the screen — an image as it is, a text as a card — and closes
    /// the panel; false when there is nothing to pin or pins are not available.
    @discardableResult
    public func pinSelectedToScreen() -> Bool {
        guard let item = selected else { return false }
        if item.kind == .image {
            guard let onPinImage, let bytes = imageBytes(of: item) else { return false }
            onClose?()
            onPinImage(bytes)
            return true
        }
        guard let onPinText, let text = PasteboardWriter.plainTextOf(payload(of: item)),
              !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return false }
        onClose?()
        onPinText(text)
        return true
    }

    /// The encoded image of an image item.
    private func imageBytes(of item: ItemSummary) -> Data? {
        let representations = (try? controller.engine.payload(id: item.id)) ?? []
        for case let .image(_, _, _, bytes) in representations { return bytes }
        return nil
    }

    /// Hands the selected image item to text recognition and closes the panel; false when the
    /// selection is not an image or recognition is not available.
    @discardableResult
    public func copyTextOfSelected() -> Bool {
        guard let item = selected, item.kind == .image, let onCopyText, let bytes = imageBytes(of: item) else {
            return false
        }
        onClose?()
        onCopyText(bytes)
        return true
    }

    /// Opens the selected image item in the editor and closes the panel; false when the
    /// selection is not an image or the editor is not available (FR-11.13).
    @discardableResult
    public func annotateSelected() -> Bool {
        // The editor reads PNG only; JPEG and GIF copies are converted first.
        guard let item = selected, item.kind == .image, let onAnnotateImage,
              let bytes = imageBytes(of: item).flatMap(CaptureImage.asPNG) else {
            return false
        }
        onClose?()
        onAnnotateImage(bytes)
        return true
    }

    /// Edits the selected item: an image opens in the editor, a text in the panel's text editor.
    /// False when there is nothing to edit.
    @discardableResult
    public func editSelected() -> Bool {
        guard let item = selected else { return false }
        if item.kind == .image { return annotateSelected() }
        guard let onEditText, let text = PasteboardWriter.plainTextOf(payload(of: item)) else { return false }
        onEditText(item, text)
        return true
    }

    /// Pastes (or with `copyOnly` copies) an edited text and closes the panel. The item it came
    /// from is unchanged; with `keepAsNewItem` the edited text is added to the history too.
    @discardableResult
    public func useEditedText(_ text: String, keepAsNewItem: Bool, copyOnly: Bool) -> ChooseResult {
        let paste = shouldPaste(copyOnly: copyOnly)
        onClose?()
        return finish(controller.useText(text, record: keepAsNewItem, paste: paste))
    }

    /// Opens the selected link item in the browser and closes the panel; false for anything but
    /// a web (http or https) link.
    @discardableResult
    public func openSelectedLink() -> Bool {
        guard let item = selected, let onOpenURL,
              let url = Self.webLink(in: payload(of: item)) else { return false }
        onClose?()
        onOpenURL(url)
        return true
    }

    /// The web link of a link item; other schemes (file, javascript, custom apps) are never opened.
    static func webLink(in representations: [PasteRepresentation]) -> URL? {
        for case let .url(text, _) in representations {
            guard let url = URL(string: text.trimmingCharacters(in: .whitespacesAndNewlines)),
                  let scheme = url.scheme?.lowercased(), ["http", "https"].contains(scheme), url.host != nil else {
                return nil
            }
            return url
        }
        return nil
    }

    /// Deletes the selected row, or every row of a ⇧↑/⇧↓ range.
    public func deleteSelected() {
        let ids = selectedRows.filter { items.indices.contains($0) }.map { items[$0].id }
        guard !ids.isEmpty else { return }
        for id in ids { _ = try? controller.engine.delete(id: id) }
        selectedIndex = selectedRows.lowerBound
        refresh()
    }

    public func clear(keepPinned: Bool) {
        _ = try? controller.engine.clear(keepPinned: keepPinned)
        refresh()
    }

    /// The full content of an item, for the preview pane. The last one is kept, because the
    /// pane redraws often; it is dropped with the panel.
    public func payload(of item: ItemSummary) -> [PasteRepresentation] {
        if let cached = cachedPayload, cached.id == item.id { return cached.representations }
        let representations = (try? controller.engine.payload(id: item.id)) ?? []
        cachedPayload = (item.id, representations)
        return representations
    }

    private var cachedPayload: (id: String, representations: [PasteRepresentation])?

    /// Thumbnails of image items, decoded at display size; dropped with the panel.
    public let thumbnails = ThumbnailCache()

    /// The thumbnail of an image item, at most `maxPixels` on its longer side.
    public func thumbnail(of item: ItemSummary, maxPixels: Int) -> CGImage? {
        guard item.kind == .image else { return nil }
        return thumbnails.thumbnail(for: item.id, maxPixels: maxPixels) {
            // The small thumbnail stored at copy time; only items from before it existed fall
            // back to the full image.
            if let stored = try? controller.engine.thumbnail(id: item.id) { return stored }
            return imageBytes(of: item)
        }
    }
}
