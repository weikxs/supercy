import Foundation

/// The panel's keys, as `KeyCommand`s: shared ones, then the history's or a group's.
extension HistoryViewModel {
    /// Runs `command`; returns whether it was handled.
    @discardableResult
    public func perform(_ command: KeyCommand, nowMs: UInt64) -> Bool {
        if let handled = performShared(command) { return handled }
        if source != .history { return performInSnippets(command) }
        switch command {
        case .togglePin: togglePinSelected(nowMs: nowMs)
        case .movePinUp: moveSelectedPin(by: -1, nowMs: nowMs)
        case .movePinDown: moveSelectedPin(by: 1, nowMs: nowMs)
        case .delete: deleteSelected()
        case .clearHistory: clear(keepPinned: true)
        case .clearAll: clear(keepPinned: false)
        case let .choose(plainText, copyOnly): chooseSelected(plainText: plainText, copyOnly: copyOnly)
        case let .selectNumber(number):
            guard let item = select(number: number) else { return false }
            choose(item)
        case let .pinKey(key):
            guard let id = select(pinKey: key) else { return false }
            choose(id: id)
        case .pinToScreen:
            return pinSelectedToScreen()
        case .copyText:
            return copyTextOfSelected()
        case .edit:
            return editSelected()
        case .openLink:
            return openSelectedLink()
        case .extendUp: extendSelection(by: -1)
        case .extendDown: extendSelection(by: 1)
        case let .merge(copyOnly):
            return mergeSelected(copyOnly: copyOnly)
        case .addToSnippets:
            return addSelectedToSnippets()
        default:
            return false
        }
        return true
    }

    /// Commands that work the same on the history and on a snippet group; `nil` for the rest.
    private func performShared(_ command: KeyCommand) -> Bool? {
        switch command {
        case .moveUp: moveSelection(by: -1)
        case .moveDown: moveSelection(by: 1)
        case .close: onClose?()
        case .openSettings: onOpenSettings?()
        case .previousSource: cycleSource(by: -1)
        case .nextSource: cycleSource(by: 1)
        default: return nil
        }
        return true
    }

    /// Keys while a group is listed; history-only commands do nothing.
    private func performInSnippets(_ command: KeyCommand) -> Bool {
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
