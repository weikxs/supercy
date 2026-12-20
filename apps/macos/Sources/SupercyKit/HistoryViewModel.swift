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
    private(set) var hasMore = false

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
    /// Called with the saved annotation of an edited image, to edit its shapes again (FR-11.15).
    public var onAnnotateSaved: ((SavedAnnotation) -> Void)?
    /// Called with a text item and its text to edit it before pasting (⌘E, FR-9.6); `nil`
    /// where editing is not available.
    public var onEditText: ((String) -> Void)?
    /// Called with a text to add to a snippet group; the view asks which one (⌘D).
    public var onAddToSnippets: ((String) -> Void)?
    /// Called to edit a snippet in the panel, or with `nil` to write a new one (⌘E, ⌘N).
    public var onEditSnippet: ((Snippet?) -> Void)?

    public init(controller: ClipboardController) {
        self.controller = controller
        settings = try? controller.engine.settings()
        refresh()
    }

    /// The settings, read when the panel opens and again by `reloadSettings` after they changed.
    public private(set) var settings: Settings?

    /// Reads the settings again (after they were saved while the panel is open).
    public func reloadSettings() {
        settings = try? controller.engine.settings()
    }

    public var selected: ItemSummary? {
        items.indices.contains(selectedIndex) ? items[selectedIndex] : nil
    }

    /// The query as searched: without spaces around it.
    var trimmedQuery: String { query.trimmingCharacters(in: .whitespaces) }

    /// Whether the plain list shows (no search): only it loads more pages and rearranges pins.
    var isPlainList: Bool { trimmedQuery.isEmpty }

    /// Reloads the list for the current query, keeping the selection in range.
    public func refresh() {
        cachedPayload = nil
        let engine = controller.engine
        let mode = settings?.searchMode ?? .fuzzy
        queryProblem = queryError(query: query, mode: mode)
        let trimmed = trimmedQuery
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

    /// Fetches the next page of the plain list (called when scrolling near the end).
    public func loadMore() {
        guard source == .history, hasMore, isPlainList else { return }
        let page = (try? controller.engine.list(kind: nil, offset: UInt32(items.count), limit: Self.pageSize)) ?? []
        hasMore = page.count == Int(Self.pageSize)
        if !page.isEmpty { items += page }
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
    func shouldPaste(copyOnly: Bool) -> Bool {
        !copyOnly && (settings?.pasteAutomatically ?? true)
    }

    /// Asks for the Accessibility permission when pasting needed it.
    func finish(_ result: ChooseResult) -> ChooseResult {
        if result == .needsAccessibility { onNeedsAccessibility?() }
        return result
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

    /// Unicode scalars asked of the core per character shown: a character can be several
    /// scalars (a CRLF, an emoji sequence), so the start must hold more than `maxChars` of them.
    static let previewScalarsPerChar = 4

    /// The start of an item's plain text for the preview pane, at most `maxChars` characters.
    /// Only the start crosses from the core, not the whole item; when it may not hold
    /// `maxChars` whole characters (very long sequences) or the item is a file list, the full
    /// content is read as before, so the text is always the same.
    public func previewText(of item: ItemSummary, maxChars: Int) -> String {
        let limit = maxChars * Self.previewScalarsPerChar
        if let start = try? controller.engine.previewText(id: item.id, maxChars: UInt32(limit)),
           start.unicodeScalars.count < limit || start.count > maxChars {
            return String(start.prefix(maxChars))
        }
        return String((PasteboardWriter.plainTextOf(payload(of: item)) ?? "").prefix(maxChars))
    }

    /// The full content of an item read once (merging, dragging), leaving the preview's cached one.
    public func payloadOnce(of item: ItemSummary) -> [PasteRepresentation] {
        if let cached = cachedPayload, cached.id == item.id { return cached.representations }
        return (try? controller.engine.payload(id: item.id)) ?? []
    }

    /// Thumbnails of image items, decoded at display size; dropped with the panel.
    public let thumbnails = ThumbnailCache()
    /// Thumbnails being decoded, and those that could not be (not tried again).
    private var thumbnailsLoading: Set<String> = []
    private var thumbnailsMissing: Set<String> = []

    /// The thumbnail of an image item, at most `maxPixels` on its longer side.
    public func thumbnail(of item: ItemSummary, maxPixels: Int) -> CGImage? {
        guard item.kind == .image else { return nil }
        return thumbnails.thumbnail(for: item.id, maxPixels: maxPixels) { thumbnailData(of: item) }
    }

    /// The encoded thumbnail: the small one stored at copy time; only items from before it
    /// existed fall back to the full image.
    private func thumbnailData(of item: ItemSummary) -> Data? {
        if let stored = try? controller.engine.thumbnail(id: item.id) { return stored }
        return imageBytes(of: item)
    }

    /// The thumbnail when it is cached; otherwise `nil` now, and `ready` is called on the main
    /// thread once it has been read and decoded on another one (rows never wait for it).
    public func thumbnail(of item: ItemSummary, maxPixels: Int, ready: @escaping () -> Void) -> CGImage? {
        guard item.kind == .image else { return nil }
        if let cached = thumbnails.cached(for: item.id, maxPixels: maxPixels) { return cached }
        let key = "\(item.id)@\(maxPixels)"
        guard !thumbnailsLoading.contains(key), !thumbnailsMissing.contains(key) else { return nil }
        thumbnailsLoading.insert(key)
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let image = self?.thumbnailData(of: item).flatMap { ThumbnailCache.decode($0, maxPixels: maxPixels) }
            DispatchQueue.main.async {
                guard let self else { return }
                self.thumbnailsLoading.remove(key)
                guard let image else {
                    self.thumbnailsMissing.insert(key)
                    return
                }
                self.thumbnails.store(image, for: item.id, maxPixels: maxPixels)
                ready()
            }
        }
        return nil
    }
}
