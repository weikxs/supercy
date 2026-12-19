import AppKit
import Combine

/// The history panel in plain AppKit: search field, list, preview and key hints. AppKit keeps
/// the menu bar process small (no SwiftUI runtime); the state and actions are the view model's,
/// keys are handled by the panel controller (`KeyCommand`).
final class HistoryPanelView: NSView, NSTableViewDataSource, NSTableViewDelegate, NSTextFieldDelegate {
    private let model: HistoryViewModel
    private let clock: Clock
    private let settings: Settings?
    private var subscriptions: Set<AnyCancellable> = []

    private let searchField = NSTextField()
    private let problemLabel = NSTextField(labelWithString: "")
    private let table = NSTableView()
    /// A plain label, not a text view: text views pull in the Services menu machinery.
    private let previewText = NSTextField(wrappingLabelWithString: "")
    private let previewScroll = NSView()
    private let detailsLabel = NSTextField(wrappingLabelWithString: "")
    /// The preview column; the text editor covers it while a text is edited before pasting.
    private let previewColumn = NSView()
    /// Created only while editing (text views pull in the Services menu machinery).
    private var editor: NSTextView?
    private var editorBox: NSView?
    private let keepAsNewItem = NSButton(checkboxWithTitle: L10n.text(.keepAsNewItem), target: nil, action: nil)
    /// What is listed: the history or a snippet group, with the group commands (FR-9.5).
    private let sourceButton = NSPopUpButton(frame: .zero, pullsDown: false)
    private let hintsLabel = NSTextField(labelWithString: "")
    /// The title of a snippet being written or changed.
    private var titleField: NSTextField?
    /// What finishing the editor does: paste the edited text, or save snippet `id` (`nil` for a new one).
    /// What the editor is for; a new snippet keeps the group listed when editing began.
    private enum EditPurpose { case paste, snippet(id: String?, group: String?) }
    /// Ids of the listed rows, to tell an added page from a new list.
    private var shownIds: [String] = []
    private var loadMoreQueued = false
    /// Rows from the end at which the next page is fetched.
    private static let loadMoreMargin = 20
    private var editPurpose = EditPurpose.paste
    private static let listWidth: CGFloat = 380
    private static let panelWidth: CGFloat = 760
    private static let fontSize: CGFloat = 13
    /// Most characters of text shown in the preview.
    private static let maxPreviewChars = 4_000
    /// Measurement diagnosis only (isolated mode): no thumbnails.
    private static let thumbnailsOff = ProcessInfo.processInfo.environment["SUPERCY_MEASURE_NO_THUMBNAILS"] == "1"
    /// Drag type of a pinned row being rearranged; carries only the row number, never content.
    private static let pinnedRowType = NSPasteboard.PasteboardType("io.github.weikxs.Supercy.pinned-row")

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

    private func build(isPaused: Bool) {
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

    private func layout(header: NSView, list: NSScrollView, hints: NSView) {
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

    private func reload() {
        shownIds = model.items.map(\.id)
        table.reloadData()
        select(model.selectedIndex)
    }

    /// A page added while scrolling is inserted without moving the list back to the selection;
    /// anything else reloads it.
    private func itemsChanged(_ items: [ItemSummary]) {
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

    private func select(_ index: Int) {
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

    private func showPreview(_ item: ItemSummary?) {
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

    // MARK: Editing a text before pasting (FR-9.6)

    var isEditing: Bool { editor != nil }

    /// Covers the preview with an editor holding `text`, and gives it the keyboard.
    func beginEditing(_ text: String) {
        beginEditing(text, purpose: .paste)
    }

    /// Opens a snippet in the editor with its title, or an empty one for a new snippet.
    func beginEditing(snippet: Snippet?) {
        beginEditing(snippet?.text ?? "", purpose: .snippet(id: snippet?.id, group: model.shownGroup), title: snippet?.title ?? "")
    }

    private func beginEditing(_ text: String, purpose: EditPurpose, title: String? = nil) {
        endEditing()
        editPurpose = purpose
        let editor = NSTextView()
        editor.isRichText = false
        editor.allowsUndo = true
        editor.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        editor.string = text
        editor.isAutomaticQuoteSubstitutionEnabled = false
        editor.isAutomaticDashSubstitutionEnabled = false
        editor.isAutomaticTextReplacementEnabled = false
        let scroll = NSScrollView()
        scroll.documentView = editor
        scroll.hasVerticalScroller = true
        scroll.borderType = .bezelBorder
        editor.minSize = NSSize(width: 0, height: 0)
        editor.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        editor.isVerticallyResizable = true
        editor.autoresizingMask = [.width]
        editor.textContainer?.widthTracksTextView = true
        keepAsNewItem.state = .off
        let isSnippet: Bool
        if case .snippet = purpose { isSnippet = true } else { isSnippet = false }
        keepAsNewItem.isHidden = isSnippet
        let hints = NSTextField(labelWithString: L10n.text(isSnippet ? .snippetEditHints : .editHints))
        hints.font = .systemFont(ofSize: 11)
        hints.textColor = .secondaryLabelColor
        let titleField = NSTextField(string: title ?? "")
        titleField.placeholderString = L10n.text(.snippetTitle)
        titleField.isHidden = !isSnippet
        self.titleField = isSnippet ? titleField : nil
        let box = NSView()
        for view in [titleField, scroll, keepAsNewItem, hints] as [NSView] {
            view.translatesAutoresizingMaskIntoConstraints = false
            box.addSubview(view)
        }
        box.translatesAutoresizingMaskIntoConstraints = false
        addSubview(box)
        NSLayoutConstraint.activate([
            box.topAnchor.constraint(equalTo: previewColumn.topAnchor),
            box.leadingAnchor.constraint(equalTo: previewColumn.leadingAnchor),
            box.trailingAnchor.constraint(equalTo: previewColumn.trailingAnchor),
            box.bottomAnchor.constraint(equalTo: previewColumn.bottomAnchor),
            titleField.topAnchor.constraint(equalTo: box.topAnchor),
            titleField.leadingAnchor.constraint(equalTo: box.leadingAnchor),
            titleField.trailingAnchor.constraint(equalTo: box.trailingAnchor),
            scroll.topAnchor.constraint(equalTo: isSnippet ? titleField.bottomAnchor : box.topAnchor,
                                        constant: isSnippet ? 6 : 0),
            scroll.leadingAnchor.constraint(equalTo: box.leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: box.trailingAnchor),
            scroll.bottomAnchor.constraint(equalTo: keepAsNewItem.topAnchor, constant: -6),
            keepAsNewItem.leadingAnchor.constraint(equalTo: box.leadingAnchor),
            keepAsNewItem.bottomAnchor.constraint(equalTo: hints.topAnchor, constant: -4),
            hints.leadingAnchor.constraint(equalTo: box.leadingAnchor),
            hints.bottomAnchor.constraint(equalTo: box.bottomAnchor),
        ])
        previewColumn.isHidden = true
        editorBox = box
        self.editor = editor
        layoutSubtreeIfNeeded()
        editor.frame.size.width = scroll.contentSize.width
        window?.makeFirstResponder(editor)
    }

    /// Closes the editor without using the text and goes back to the list.
    func endEditing() {
        guard editor != nil else { return }
        editorBox?.removeFromSuperview()
        editorBox = nil
        editor = nil
        titleField = nil
        previewColumn.isHidden = false
        focusSearch()
    }

    /// Pastes (or copies) the edited text, and the panel closes; or saves the snippet and goes
    /// back to the list.
    func finishEditing(copyOnly: Bool) {
        guard let text = editor?.string, !text.isEmpty else { return }
        if case let .snippet(id, group) = editPurpose {
            do {
                try model.saveSnippet(id: id, title: titleField?.stringValue ?? "", text: text, in: group)
                endEditing()
            } catch {
                NSSound.beep()
                problemLabel.stringValue = SettingsModel.message(error)
            }
            return
        }
        let keep = keepAsNewItem.state == .on
        model.useEditedText(text, keepAsNewItem: keep, copyOnly: copyOnly)
    }

    @objc private func clicked() {
        let row = table.clickedRow
        guard row >= 0, row < model.rowCount else { return }
        model.selectedIndex = row
        if model.source == .history {
            model.choose(model.items[row])
        } else {
            model.chooseSnippet(model.snippetRows[row], copyOnly: false)
        }
    }

    // MARK: Snippet groups (FR-9.5)

    private func sourceChanged(_ source: PanelSource) {
        rebuildSources()
        hintsLabel.stringValue = L10n.text(source == .history ? .keyHints : .snippetKeyHints)
        problemLabel.stringValue = ""
        reload()
    }

    /// The menu of the source button: the history, each group, then the group commands.
    private func rebuildSources() {
        let menu = NSMenu()
        let history = NSMenuItem(title: L10n.text(.historySource), action: nil, keyEquivalent: "")
        history.representedObject = PanelSourceBox(.history)
        menu.addItem(history)
        for group in model.shelf.groups {
            let item = NSMenuItem(title: "\(group.name) (\(group.count))", action: nil, keyEquivalent: "")
            item.representedObject = PanelSourceBox(.group(group.id))
            menu.addItem(item)
        }
        menu.addItem(.separator())
        let commands: [(L10nKey, GroupCommand)] = [(.newGroup, .create), (.renameGroup, .rename), (.deleteGroup, .delete)]
        for (key, command) in commands {
            if command != .create, model.source == .history { continue }
            let item = NSMenuItem(title: L10n.text(key), action: nil, keyEquivalent: "")
            item.representedObject = command.rawValue
            menu.addItem(item)
        }
        sourceButton.menu = menu
        let index = menu.items.firstIndex { ($0.representedObject as? PanelSourceBox)?.source == model.source } ?? 0
        sourceButton.selectItem(at: index)
    }

    private enum GroupCommand: String { case create, rename, delete }

    @objc private func sourceChosen() {
        guard let item = sourceButton.selectedItem else { return }
        if let box = item.representedObject as? PanelSourceBox {
            model.show(box.source)
        } else if let raw = item.representedObject as? String, let command = GroupCommand(rawValue: raw) {
            rebuildSources()
            run(command)
        }
        focusSearch()
    }

    private func run(_ command: GroupCommand) {
        switch command {
        case .create:
            askName(L10n.text(.newGroup), initial: "") { [weak self] name in try self?.model.createGroup(named: name) }
        case .rename:
            guard case let .group(id) = model.source, let group = model.shelf.group(id) else { return }
            askName(L10n.text(.renameGroup), initial: group.name) { [weak self] name in
                try self?.model.shelf.renameGroup(id, to: name)
                self?.rebuildSources()
            }
        case .delete:
            guard case let .group(id) = model.source, let group = model.shelf.group(id), let window else { return }
            let alert = NSAlert()
            alert.messageText = String(format: L10n.text(.deleteGroupConfirm), group.name)
            alert.addButton(withTitle: L10n.text(.delete))
            alert.addButton(withTitle: L10n.text(.cancel))
            alert.beginSheetModal(for: window) { [weak self] response in
                guard response == .alertFirstButtonReturn else { return }
                do {
                    try self?.model.deleteShownGroup()
                } catch {
                    NSSound.beep()
                    self?.problemLabel.stringValue = SettingsModel.message(error)
                }
            }
        }
    }

    /// Asks for a group name in a sheet on the panel, then runs `apply`; errors are shown.
    private func askName(_ title: String, initial: String, apply: @escaping (String) throws -> Void) {
        guard let window else { return }
        let alert = NSAlert()
        alert.messageText = title
        let field = NSTextField(string: initial)
        field.placeholderString = L10n.text(.groupName)
        field.frame = NSRect(x: 0, y: 0, width: 260, height: 24)
        alert.accessoryView = field
        alert.addButton(withTitle: L10n.text(.add))
        alert.addButton(withTitle: L10n.text(.cancel))
        alert.window.initialFirstResponder = field
        alert.beginSheetModal(for: window) { [weak self] response in
            guard response == .alertFirstButtonReturn else { return }
            do {
                try apply(field.stringValue)
            } catch {
                NSSound.beep()
                self?.problemLabel.stringValue = SettingsModel.message(error)
            }
        }
    }

    /// ⌘D: a menu of the groups at the selected row; choosing one adds `text` to it.
    func offerToGroups(_ text: String) {
        let menu = NSMenu()
        for group in model.shelf.groups {
            let item = NSMenuItem(title: group.name, action: #selector(addToGroup(_:)), keyEquivalent: "")
            item.target = self
            item.representedObject = GroupText(group: group.id, name: group.name, text: text)
            menu.addItem(item)
        }
        if !model.shelf.groups.isEmpty { menu.addItem(.separator()) }
        let create = NSMenuItem(title: L10n.text(.newGroup), action: #selector(addToNewGroup(_:)), keyEquivalent: "")
        create.target = self
        create.representedObject = text
        menu.addItem(create)
        let row = max(0, model.selectedIndex)
        let rect = row < table.numberOfRows ? table.rect(ofRow: row) : table.visibleRect
        menu.popUp(positioning: nil, at: NSPoint(x: rect.minX + 40, y: rect.maxY), in: table)
    }

    @objc private func addToGroup(_ sender: NSMenuItem) {
        guard let target = sender.representedObject as? GroupText else { return }
        add(target.text, to: target.group, name: target.name)
    }

    @objc private func addToNewGroup(_ sender: NSMenuItem) {
        guard let text = sender.representedObject as? String else { return }
        askName(L10n.text(.newGroup), initial: "") { [weak self] name in
            guard let self else { return }
            let id = try self.model.shelf.createGroup(named: name)
            self.add(text, to: id, name: name)
            self.rebuildSources()
        }
    }

    private func add(_ text: String, to group: String, name: String) {
        do {
            try model.shelf.add(title: "", text: text, to: group)
            problemLabel.textColor = .secondaryLabelColor
            problemLabel.stringValue = String(format: L10n.text(.addedToGroup), name)
            rebuildSources()
        } catch {
            NSSound.beep()
            problemLabel.textColor = .systemRed
            problemLabel.stringValue = SettingsModel.message(error)
        }
    }

    func controlTextDidChange(_ notification: Notification) {
        model.query = searchField.stringValue
    }

    func numberOfRows(in tableView: NSTableView) -> Int {
        model.rowCount
    }

    // MARK: Dragging rows out, and rearranging pinned items by drag and drop

    /// A row's content for another app, plus (for a pinned row) its row number for rearranging.
    func tableView(_ tableView: NSTableView, pasteboardWriterForRow row: Int) -> NSPasteboardWriting? {
        if model.source != .history {
            guard model.snippetRows.indices.contains(row) else { return nil }
            let item = NSPasteboardItem()
            item.setString(model.snippetRows[row].text, forType: .string)
            return item
        }
        guard model.items.indices.contains(row) else { return nil }
        let entries = PasteboardWriter.items(for: model.payload(of: model.items[row]), plainText: false).first ?? []
        let item = NSPasteboardItem(entries: entries)
        if model.pinnedRows?.contains(row) == true { item.setString(String(row), forType: Self.pinnedRowType) }
        return item.types.isEmpty ? nil : item
    }

    func tableView(_ tableView: NSTableView, validateDrop info: NSDraggingInfo, proposedRow row: Int,
                   proposedDropOperation dropOperation: NSTableView.DropOperation) -> NSDragOperation {
        guard dropOperation == .above, info.draggingSource as? NSTableView === table,
              info.draggingPasteboard.types?.contains(Self.pinnedRowType) == true,
              let rows = model.pinnedRows, (rows.lowerBound...rows.upperBound + 1).contains(row) else { return [] }
        return .move
    }

    func tableView(_ tableView: NSTableView, acceptDrop info: NSDraggingInfo, row: Int,
                   dropOperation: NSTableView.DropOperation) -> Bool {
        guard let text = info.draggingPasteboard.string(forType: Self.pinnedRowType), let from = Int(text) else {
            return false
        }
        return model.movePin(fromRow: from, toRow: row, nowMs: clock.nowMs())
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        let row = table.selectedRow
        // Clicks select one row; ranges come from ⇧↑/⇧↓ (the model's selection).
        if row >= 0, row != model.selectedIndex, table.selectedRowIndexes.count == 1 { model.selectedIndex = row }
    }

    private var imageHeight: CGFloat { CGFloat(settings?.imagePreviewHeight ?? 40) }

    func tableView(_ tableView: NSTableView, heightOfRow row: Int) -> CGFloat {
        guard model.items.indices.contains(row), model.items[row].kind == .image else { return RowPresentation.rowHeight }
        return max(RowPresentation.rowHeight, imageHeight + 6)
    }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        if model.source != .history {
            guard model.snippetRows.indices.contains(row) else { return nil }
            let cell = (tableView.makeView(withIdentifier: HistoryCell.identifier, owner: self) as? HistoryCell) ?? HistoryCell()
            cell.show(snippet: model.snippetRows[row], index: row, fontSize: Self.fontSize)
            return cell
        }
        guard model.items.indices.contains(row) else { return nil }
        if row >= model.items.count - Self.loadMoreMargin, !loadMoreQueued {
            loadMoreQueued = true
            DispatchQueue.main.async { [weak self] in
                self?.model.loadMore()
                self?.loadMoreQueued = false
            }
        }
        let cell = (tableView.makeView(withIdentifier: HistoryCell.identifier, owner: self) as? HistoryCell) ?? HistoryCell()
        let item = model.items[row]
        let thumbnail = item.kind == .image && !Self.thumbnailsOff
            ? model.thumbnail(of: item, maxPixels: Int(imageHeight * (window?.backingScaleFactor ?? 2)))
            : nil
        cell.show(item: item, index: row, settings: settings, thumbnail: thumbnail, imageHeight: imageHeight,
                  fontSize: Self.fontSize)
        return cell
    }
}

/// One row: icon or thumbnail, title, pin mark and shortcut hint.
final class HistoryCell: NSTableCellView {
    static let identifier = NSUserInterfaceItemIdentifier("HistoryCell")
    private let icon = NSImageView()
    private let title = NSTextField(labelWithString: "")
    private let hint = NSTextField(labelWithString: "")
    private var iconWidth: NSLayoutConstraint!
    private var iconHeight: NSLayoutConstraint!

    init() {
        super.init(frame: .zero)
        identifier = Self.identifier
        title.lineBreakMode = .byTruncatingTail
        hint.font = .monospacedSystemFont(ofSize: 11, weight: .regular)
        hint.textColor = .secondaryLabelColor
        icon.imageScaling = .scaleProportionallyDown
        for view in [icon, title, hint] {
            view.translatesAutoresizingMaskIntoConstraints = false
            addSubview(view)
        }
        iconWidth = icon.widthAnchor.constraint(equalToConstant: 16)
        iconHeight = icon.heightAnchor.constraint(equalToConstant: 16)
        title.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        NSLayoutConstraint.activate([
            iconWidth, iconHeight,
            icon.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 10),
            icon.centerYAnchor.constraint(equalTo: centerYAnchor),
            title.leadingAnchor.constraint(equalTo: icon.trailingAnchor, constant: 8),
            title.centerYAnchor.constraint(equalTo: centerYAnchor),
            hint.leadingAnchor.constraint(greaterThanOrEqualTo: title.trailingAnchor, constant: 6),
            hint.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -10),
            hint.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    func show(item: ItemSummary, index: Int, settings: Settings?, thumbnail: CGImage?, imageHeight: CGFloat,
              fontSize: CGFloat) {
        if let thumbnail {
            icon.image = NSImage(cgImage: thumbnail, size: .zero)
            iconHeight.constant = imageHeight
            iconWidth.constant = min(imageHeight * 3, imageHeight * CGFloat(thumbnail.width) / CGFloat(max(1, thumbnail.height)))
        } else {
            icon.image = NSImage(systemSymbolName: RowPresentation.symbol(item.kind),
                                 accessibilityDescription: RowPresentation.kindName(item.kind))
            icon.contentTintColor = .secondaryLabelColor
            iconHeight.constant = 16
            iconWidth.constant = 16
        }
        title.attributedStringValue = RowPresentation.title(for: item, showSpecialChars: settings?.showSpecialChars ?? false,
                                                           fontSize: fontSize,
                                                           maxLength: Int(settings?.titleLength ?? UInt32(RowPresentation.defaultTitleLength)))
        let pinned = item.pinned ? "📌 " : ""
        let locked = item.sensitiveUntilMs != nil ? "🔒 " : ""
        hint.stringValue = locked + pinned + RowPresentation.hint(for: item, index: index)
        setAccessibilityLabel(title.stringValue)
    }

    func show(snippet: Snippet, index: Int, fontSize: CGFloat) {
        icon.image = NSImage(systemSymbolName: "text.quote", accessibilityDescription: nil)
        icon.contentTintColor = .secondaryLabelColor
        iconHeight.constant = 16
        iconWidth.constant = 16
        title.attributedStringValue = NSAttributedString(
            string: SnippetShelf.title(of: snippet), attributes: [.font: NSFont.systemFont(ofSize: fontSize)])
        hint.stringValue = index < 9 ? "⌘\(index + 1)" : ""
        setAccessibilityLabel(title.stringValue)
    }
}

/// A source in a menu item (menu items hold objects).
private final class PanelSourceBox {
    let source: PanelSource
    init(_ source: PanelSource) { self.source = source }
}

/// A text to add to a group, held by its menu item.
private final class GroupText {
    let group: String
    let name: String
    let text: String
    init(group: String, name: String, text: String) {
        self.group = group
        self.name = name
        self.text = text
    }
}
