import AppKit

/// The list: clicks, rows, drag and drop, and paging.
extension HistoryPanelView {
    @objc func clicked() {
        let row = table.clickedRow
        guard row >= 0, row < model.rowCount else { return }
        model.selectedIndex = row
        if model.source == .history {
            model.choose(model.items[row])
        } else {
            model.chooseSnippet(model.snippetRows[row], copyOnly: false)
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
        let entries = PasteboardWriter.items(for: model.payloadOnce(of: model.items[row]), plainText: false).first ?? []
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

    var imageHeight: CGFloat { CGFloat(settings?.imagePreviewHeight ?? 40) }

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
        let pixels = Int(imageHeight * (window?.backingScaleFactor ?? 2))
        let ready: () -> Void = { [weak self] in self?.thumbnailReady(for: item.id) }
        let thumbnail = item.kind == .image && !Self.thumbnailsOff
            ? model.thumbnail(of: item, maxPixels: pixels, ready: ready)
            : nil
        cell.show(item: item, index: row, settings: settings, thumbnail: thumbnail, imageHeight: imageHeight,
                  fontSize: Self.fontSize)
        return cell
    }

    /// Shows a thumbnail decoded meanwhile, if its row is still listed.
    func thumbnailReady(for id: String) {
        guard model.source == .history, let row = model.items.firstIndex(where: { $0.id == id }) else { return }
        table.reloadData(forRowIndexes: IndexSet(integer: row), columnIndexes: IndexSet(integer: 0))
    }
}
