import AppKit

/// The panel's text editor: editing a text before pasting, and writing snippets.
extension HistoryPanelView {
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

    func beginEditing(_ text: String, purpose: EditPurpose, title: String? = nil) {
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
}
