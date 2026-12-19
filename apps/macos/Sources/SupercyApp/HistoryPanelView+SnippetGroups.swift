import AppKit

/// The source popup and the snippet group commands (FR-9.5).
extension HistoryPanelView {
    func sourceChanged(_ source: PanelSource) {
        rebuildSources()
        hintsLabel.stringValue = L10n.text(source == .history ? .keyHints : .snippetKeyHints)
        problemLabel.stringValue = ""
        reload()
    }

    /// The menu of the source button: the history, each group, then the group commands.
    func rebuildSources() {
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

    enum GroupCommand: String { case create, rename, delete }

    @objc func sourceChosen() {
        guard let item = sourceButton.selectedItem else { return }
        if let box = item.representedObject as? PanelSourceBox {
            model.show(box.source)
        } else if let raw = item.representedObject as? String, let command = GroupCommand(rawValue: raw) {
            rebuildSources()
            run(command)
        }
        focusSearch()
    }

    func run(_ command: GroupCommand) {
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
    func askName(_ title: String, initial: String, apply: @escaping (String) throws -> Void) {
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

    @objc func addToGroup(_ sender: NSMenuItem) {
        guard let target = sender.representedObject as? GroupText else { return }
        add(target.text, to: target.group, name: target.name)
    }

    @objc func addToNewGroup(_ sender: NSMenuItem) {
        guard let text = sender.representedObject as? String else { return }
        askName(L10n.text(.newGroup), initial: "") { [weak self] name in
            guard let self else { return }
            let id = try self.model.shelf.createGroup(named: name)
            self.add(text, to: id, name: name)
            self.rebuildSources()
        }
    }

    func add(_ text: String, to group: String, name: String) {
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
