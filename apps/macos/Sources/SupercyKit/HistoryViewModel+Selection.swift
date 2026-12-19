import Foundation

/// Moving and extending the selection, and choosing by number or pin letter.
extension HistoryViewModel {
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
            return PasteboardWriter.plainTextOf(payloadOnce(of: items[row]))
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

    public func moveSelection(by offset: Int) {
        selectionAnchor = nil
        guard rowCount > 0 else { return }
        if selectedIndex + offset >= rowCount - 1 { loadMore() }
        selectedIndex = max(0, min(rowCount - 1, selectedIndex + offset))
    }

    /// ⌘1–⌘9: selects the n-th listed row (1-based), of the history or of a snippet group;
    /// false when there is no such row.
    @discardableResult
    public func select(number: Int) -> Bool {
        let index = number - 1
        guard (0..<rowCount).contains(index) else { return false }
        selectedIndex = index
        return true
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
}
