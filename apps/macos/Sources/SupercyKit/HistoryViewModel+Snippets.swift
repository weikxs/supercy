import Foundation

/// The panel's snippet groups (FR-9.5): switching what is listed, using, adding, editing and
/// deleting snippets.
extension HistoryViewModel {
    /// Rows listed: history items or snippets.
    public var rowCount: Int { source == .history ? items.count : snippetRows.count }

    public var selectedSnippet: Snippet? {
        snippetRows.indices.contains(selectedIndex) ? snippetRows[selectedIndex] : nil
    }

    /// Lists `source` from the top.
    public func show(_ source: PanelSource) {
        self.source = source
        selectedIndex = 0
        refresh()
    }

    /// ⌘[ / ⌘]: the previous or next of the history and the groups.
    public func cycleSource(by step: Int) {
        show(shelf.source(from: source, step: step))
    }

    /// Pastes (or copies) a snippet's text and closes the panel.
    @discardableResult
    public func chooseSnippet(_ snippet: Snippet, copyOnly: Bool) -> ChooseResult {
        useEditedText(snippet.text, keepAsNewItem: false, copyOnly: copyOnly)
    }

    /// ⌘D in the history: offers the selected text (or the merged selection) to a group.
    @discardableResult
    public func addSelectedToSnippets() -> Bool {
        guard source == .history, let onAddToSnippets else { return false }
        let text = mergedSelection ?? selected.flatMap { item in
            item.kind == .image ? nil : PasteboardWriter.plainTextOf(payload(of: item))
        }
        guard let text, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return false }
        onAddToSnippets(text)
        return true
    }

    /// The group a new snippet goes to: the listed one.
    public var shownGroup: String? {
        if case let .group(group) = source { return group }
        return nil
    }

    /// Saves a snippet: changes snippet `id`, or adds a new one to `group` (the group listed
    /// when editing began, so switching the list meanwhile does not move or lose it).
    public func saveSnippet(id: String?, title: String, text: String, in group: String? = nil) throws {
        if let id {
            try shelf.update(id, title: title, text: text)
        } else if let group = group ?? shownGroup {
            try shelf.add(title: title, text: text, to: group)
        } else {
            throw SupercyError.InvalidSnippet(message: L10n.text(.snippetNeedsGroup))
        }
        refresh()
    }

    public func deleteSelectedSnippet() {
        guard let snippet = selectedSnippet else { return }
        try? shelf.delete(snippet.id)
        refresh()
    }

    /// Creates a group and lists it.
    public func createGroup(named name: String) throws {
        let id = try shelf.createGroup(named: name)
        show(.group(id))
    }

    /// Deletes the listed group with its snippets and goes back to the history.
    public func deleteShownGroup() throws {
        guard case let .group(group) = source else { return }
        try shelf.deleteGroup(group)
        show(.history)
    }

    /// Keys while a group is listed; history-only commands do nothing.
    func performInSnippets(_ command: KeyCommand) -> Bool {
        switch command {
        case let .choose(_, copyOnly):
            guard let snippet = selectedSnippet else { return false }
            chooseSnippet(snippet, copyOnly: copyOnly)
        case let .selectNumber(number):
            guard snippetRows.indices.contains(number - 1) else { return false }
            selectedIndex = number - 1
            chooseSnippet(snippetRows[number - 1], copyOnly: false)
        case .edit:
            guard let snippet = selectedSnippet, let onEditSnippet else { return false }
            onEditSnippet(snippet)
        case .newSnippet:
            guard let onEditSnippet else { return false }
            onEditSnippet(nil)
        case .delete: deleteSelectedSnippet()
        default: return false
        }
        return true
    }
}
