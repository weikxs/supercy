import Foundation

/// What can be done with the selected item: pin it, read its text, edit it, open its link, delete it.
extension HistoryViewModel {
    /// Pins the selected item to the screen — an image as it is, a text as a card — and closes
    /// the panel; false when there is nothing to pin or pins are not available.
    @discardableResult
    public func pinSelectedToScreen() -> Bool {
        guard let item = selected else { return false }
        if item.kind == .image { return handOffSelectedImage(to: onPinImage) }
        guard let onPinText, let text = PasteboardWriter.plainTextOf(payload(of: item)),
              !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return false }
        onClose?()
        onPinText(text)
        return true
    }

    /// The encoded image of an image item.
    func imageBytes(of item: ItemSummary) -> Data? {
        let representations = (try? controller.engine.payload(id: item.id)) ?? []
        for case let .image(_, _, _, bytes) in representations { return bytes }
        return nil
    }

    /// Closes the panel and hands the selected image item's bytes, made ready by `prepare`, to
    /// `action`; false when the selection is not an image or `action` is not available.
    private func handOffSelectedImage(to action: ((Data) -> Void)?,
                                      prepare: (Data) -> Data? = { $0 }) -> Bool {
        guard let item = selected, item.kind == .image, let action,
              let bytes = imageBytes(of: item).flatMap(prepare) else { return false }
        onClose?()
        action(bytes)
        return true
    }

    /// Hands the selected image item to text recognition and closes the panel; false when the
    /// selection is not an image or recognition is not available.
    @discardableResult
    public func copyTextOfSelected() -> Bool {
        handOffSelectedImage(to: onCopyText)
    }

    /// Opens the selected image item in the editor and closes the panel; false when the
    /// selection is not an image or the editor is not available (FR-11.13).
    @discardableResult
    public func annotateSelected() -> Bool {
        // An image made in the editor opens with its shapes, to be changed again (FR-11.15).
        if let item = selected, item.kind == .image, let onAnnotateSaved,
           let saved = try? controller.engine.annotation(id: item.id) {
            onClose?()
            onAnnotateSaved(saved)
            return true
        }
        // The editor reads PNG only; JPEG and GIF copies are converted first.
        return handOffSelectedImage(to: onAnnotateImage, prepare: CaptureImage.asPNG)
    }

    /// Edits the selected item: an image opens in the editor, a text in the panel's text editor.
    /// False when there is nothing to edit.
    @discardableResult
    public func editSelected() -> Bool {
        guard let item = selected else { return false }
        if item.kind == .image { return annotateSelected() }
        guard let onEditText, let text = PasteboardWriter.plainTextOf(payload(of: item)) else { return false }
        onEditText(text)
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
}
