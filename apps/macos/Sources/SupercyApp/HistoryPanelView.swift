import AppKit
import Combine

/// The history panel in plain AppKit: search field, list, preview and key hints. AppKit keeps
/// the menu bar process small (no SwiftUI runtime); the state and actions are the view model's,
/// keys are handled by the panel controller (`KeyCommand`).
final class HistoryPanelView: NSView, NSTableViewDataSource, NSTableViewDelegate, NSTextFieldDelegate {
    let model: HistoryViewModel
    let clock: Clock
    let settings: Settings?
    var subscriptions: Set<AnyCancellable> = []

    let searchField = NSTextField()
    let problemLabel = NSTextField(labelWithString: "")
    let table = NSTableView()
    /// A plain label, not a text view: text views pull in the Services menu machinery.
    let previewText = NSTextField(wrappingLabelWithString: "")
    let previewScroll = NSView()
    let detailsLabel = NSTextField(wrappingLabelWithString: "")
    /// The preview column; the text editor covers it while a text is edited before pasting.
    let previewColumn = NSView()
    /// Created only while editing (text views pull in the Services menu machinery).
    var editor: NSTextView?
    var editorBox: NSView?
    let keepAsNewItem = NSButton(checkboxWithTitle: L10n.text(.keepAsNewItem), target: nil, action: nil)
    /// What is listed: the history or a snippet group, with the group commands (FR-9.5).
    let sourceButton = NSPopUpButton(frame: .zero, pullsDown: false)
    let hintsLabel = NSTextField(labelWithString: "")
    /// The title of a snippet being written or changed.
    var titleField: NSTextField?
    /// What the editor is for; a new snippet keeps the group listed when editing began.
    enum EditPurpose { case paste, snippet(id: String?, group: String?) }
    /// Ids of the listed rows, to tell an added page from a new list.
    var shownIds: [String] = []
    var loadMoreQueued = false
    /// Rows from the end at which the next page is fetched.
    static let loadMoreMargin = 20
    var editPurpose = EditPurpose.paste
    static let listWidth: CGFloat = 380
    static let panelWidth: CGFloat = 760
    static let fontSize: CGFloat = 13
    /// Most characters of text shown in the preview.
    static let maxPreviewChars = 4_000
    /// Measurement diagnosis only (isolated mode): no thumbnails.
    static let thumbnailsOff = ProcessInfo.processInfo.environment["SUPERCY_MEASURE_NO_THUMBNAILS"] == "1"
    /// Drag type of a pinned row being rearranged; carries only the row number, never content.
    static let pinnedRowType = NSPasteboard.PasteboardType("io.github.weikxs.Supercy.pinned-row")

    init(model: HistoryViewModel, isPaused: Bool, clock: Clock) {
        self.model = model
        self.clock = clock
        settings = model.settings
        let rows = CGFloat(settings?.visibleItems ?? 20)
        super.init(frame: NSRect(x: 0, y: 0, width: Self.panelWidth, height: rows * RowPresentation.rowHeight + 110))
        build(isPaused: isPaused)
        // @Published sends before the value changes: the view reads the model once it has.
        model.$items.receive(on: DispatchQueue.main)
            .sink { [weak self] items in self?.itemsChanged(items) }.store(in: &subscriptions)
        model.$selectedIndex.receive(on: DispatchQueue.main)
            .sink { [weak self] index in self?.select(index) }.store(in: &subscriptions)
        model.$selectionAnchor.sink { [weak self] _ in
            DispatchQueue.main.async { self?.select(self?.model.selectedIndex ?? 0) }
        }.store(in: &subscriptions)
        model.$snippetRows.sink { [weak self] _ in DispatchQueue.main.async { self?.reload() } }.store(in: &subscriptions)
        model.$source.sink { [weak self] source in
            DispatchQueue.main.async { self?.sourceChanged(source) }
        }.store(in: &subscriptions)
        model.$queryProblem.sink { [weak self] problem in
            self?.problemLabel.textColor = .systemRed
            self?.problemLabel.stringValue = problem == nil ? "" : L10n.text(.invalidRegex)
        }.store(in: &subscriptions)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    /// The search field takes the keyboard when the panel opens.
    func focusSearch() {
        window?.makeFirstResponder(searchField)
    }

    // MARK: Layout

    func build(isPaused: Bool) {
        searchField.placeholderString = L10n.text(.searchPlaceholder)
        searchField.font = .systemFont(ofSize: 17)
        searchField.isBordered = false
        searchField.drawsBackground = false
        searchField.focusRingType = .none
        searchField.delegate = self
        searchField.setAccessibilityLabel(L10n.text(.searchPlaceholder))
        problemLabel.textColor = .systemRed
        problemLabel.font = .systemFont(ofSize: 11)
        let paused = NSTextField(labelWithString: isPaused ? L10n.text(.paused) : "")
        paused.textColor = .systemOrange
        sourceButton.target = self
        sourceButton.action = #selector(sourceChosen)
        sourceButton.setContentHuggingPriority(.required, for: .horizontal)
        let header = NSStackView(views: [sourceButton, searchField, paused])
        let hints = hintsLabel
        hints.stringValue = L10n.text(.keyHints)
        hints.font = .systemFont(ofSize: 11)
        hints.textColor = .secondaryLabelColor
        hints.lineBreakMode = .byTruncatingTail
        rebuildSources()
        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("item"))
        table.addTableColumn(column)
        table.headerView = nil
        table.allowsMultipleSelection = true
        table.dataSource = self
        table.delegate = self
        table.target = self
        table.action = #selector(clicked)
        table.registerForDraggedTypes([Self.pinnedRowType])
        table.draggingDestinationFeedbackStyle = .gap
        // Rows can be dragged into other apps (FR-9.9), as a copy of the item.
        table.setDraggingSourceOperationMask(.copy, forLocal: false)
        table.style = .plain
        table.intercellSpacing = .zero
        let listScroll = NSScrollView()
        listScroll.documentView = table
        listScroll.hasVerticalScroller = true
        listScroll.drawsBackground = false
        previewText.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        previewText.isSelectable = false
        previewText.maximumNumberOfLines = 40
        previewText.lineBreakMode = .byCharWrapping
        previewText.translatesAutoresizingMaskIntoConstraints = false
        previewScroll.addSubview(previewText)
        NSLayoutConstraint.activate([
            previewText.topAnchor.constraint(equalTo: previewScroll.topAnchor),
            previewText.leadingAnchor.constraint(equalTo: previewScroll.leadingAnchor),
            previewText.trailingAnchor.constraint(equalTo: previewScroll.trailingAnchor),
        ])
        detailsLabel.font = .systemFont(ofSize: 11)
        detailsLabel.textColor = .secondaryLabelColor
        layout(header: header, list: listScroll, hints: hints)
    }

    func layout(header: NSView, list: NSScrollView, hints: NSView) {
        let preview = previewColumn
        for view in [previewScroll, detailsLabel] { preview.addSubview(view) }
        for view in [header, problemLabel, list, preview, hints] { addSubview(view) }
        for view in [header, problemLabel, list, preview, hints, previewScroll, detailsLabel] {
            view.translatesAutoresizingMaskIntoConstraints = false
        }
        NSLayoutConstraint.activate([
            header.topAnchor.constraint(equalTo: topAnchor, constant: 10),
            header.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 12),
            header.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -12),
            problemLabel.topAnchor.constraint(equalTo: header.bottomAnchor, constant: 2),
            problemLabel.leadingAnchor.constraint(equalTo: header.leadingAnchor),
            list.topAnchor.constraint(equalTo: problemLabel.bottomAnchor, constant: 6),
            list.leadingAnchor.constraint(equalTo: leadingAnchor),
            list.widthAnchor.constraint(equalToConstant: Self.listWidth),
            list.bottomAnchor.constraint(equalTo: hints.topAnchor, constant: -6),
            preview.topAnchor.constraint(equalTo: list.topAnchor),
            preview.leadingAnchor.constraint(equalTo: list.trailingAnchor, constant: 10),
            preview.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -10),
            preview.bottomAnchor.constraint(equalTo: list.bottomAnchor),
            previewScroll.topAnchor.constraint(equalTo: preview.topAnchor),
            previewScroll.leadingAnchor.constraint(equalTo: preview.leadingAnchor),
            previewScroll.trailingAnchor.constraint(equalTo: preview.trailingAnchor),
            previewScroll.bottomAnchor.constraint(equalTo: detailsLabel.topAnchor, constant: -8),
            detailsLabel.leadingAnchor.constraint(equalTo: preview.leadingAnchor),
            detailsLabel.trailingAnchor.constraint(equalTo: preview.trailingAnchor),
            detailsLabel.bottomAnchor.constraint(equalTo: preview.bottomAnchor),
            hints.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 12),
            hints.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor, constant: -12),
            hints.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -6),
        ])
    }

    // MARK: Data

    func reload() {
        shownIds = model.items.map(\.id)
        table.reloadData()
        select(model.selectedIndex)
    }

    /// A page added while scrolling is inserted without moving the list back to the selection;
    /// anything else reloads it.
    func itemsChanged(_ items: [ItemSummary]) {
        loadMoreQueued = false
        let shown = shownIds.count
        guard model.source == .history, shown > 0, items.count > shown,
              items.prefix(shown).map(\.id) == shownIds else {
            reload()
            return
        }
        shownIds = items.map(\.id)
        table.insertRows(at: IndexSet(integersIn: shown..<items.count), withAnimation: [])
    }

    func select(_ index: Int) {
        guard index >= 0, index < model.rowCount else {
            showPreview(nil)
            return
        }
        table.selectRowIndexes(IndexSet(integersIn: model.selectedRows), byExtendingSelection: false)
        table.scrollRowToVisible(index)
        if model.source == .history {
            showPreview(model.items[index])
        } else {
            let snippet = model.snippetRows[index]
            previewText.stringValue = PreviewFormatter.displayable(String(snippet.text.prefix(Self.maxPreviewChars)))
            detailsLabel.stringValue = snippet.title
        }
    }

    func showPreview(_ item: ItemSummary?) {
        if model.source != .history, item == nil {
            previewText.stringValue = model.query.isEmpty ? L10n.text(.noSnippets) : L10n.text(.noMatches)
            detailsLabel.stringValue = ""
            return
        }
        guard let item else {
            previewText.stringValue = model.query.isEmpty ? L10n.text(.emptyHistory) : L10n.text(.noMatches)
            detailsLabel.stringValue = ""
            return
        }
        // Images show only their row thumbnail and details: no large preview is decoded.
        if item.kind == .image {
            previewText.stringValue = L10n.text(.kindImage)
        } else {
            let payload = model.payload(of: item)
            previewText.stringValue = PreviewFormatter.displayable(
                String((PasteboardWriter.plainTextOf(payload) ?? "").prefix(Self.maxPreviewChars)))
        }
        detailsLabel.stringValue = RowPresentation.details(for: item)
    }
}

