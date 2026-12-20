import AppKit

/// A panel that takes the keyboard without activating Supercy, so the app you were using
/// stays in front and receives the paste.
/// Shows the history panel and routes its keys to the view model.
final class HistoryPanelController: NSObject, NSWindowDelegate {
    private let controller: ClipboardController
    private let clock: Clock
    private var panel: KeyablePanel?
    private var model: HistoryViewModel?
    private var view: HistoryPanelView?
    private var keyMonitor: Any?
    private var lastOrigin: NSPoint?
    var onOpenSettings: (() -> Void)?
    var onNeedsAccessibility: (() -> Void)?
    /// Shows an image item on screen (⌥T); `nil` where pins are not available.
    var onPinImage: ((Data) -> Void)?
    /// Shows a text item on screen as a card (⌥T); `nil` where pins are not available.
    var onPinText: ((String) -> Void)?
    /// Copies the text in an image item (⌘⇧C); `nil` where text recognition is not available.
    var onCopyText: ((Data) -> Void)?
    /// Opens an image item in the editor (⌘E); `nil` where the editor is not available.
    var onAnnotateImage: ((Data) -> Void)?
    var onAnnotateSaved: ((SavedAnnotation) -> Void)?
    /// Called after the panel closed and released its views (to hand memory back).
    var onClosed: (() -> Void)?
    /// Places the panel off screen (scripted measurements only).
    var offscreen = false

    init(controller: ClipboardController, clock: Clock) {
        self.controller = controller
        self.clock = clock
    }

    var isShown: Bool { panel?.isVisible ?? false }

    func toggle(near statusButton: NSStatusBarButton?) {
        isShown ? close() : show(near: statusButton)
    }

    func show(near statusButton: NSStatusBarButton?) {
        // Already open (the menu's Open History while the shortcut opened it): bring it forward.
        if let panel, panel.isVisible {
            panel.makeKeyAndOrderFront(nil)
            return
        }
        controller.tick()
        let model = HistoryViewModel(controller: controller)
        model.onClose = { [weak self] in self?.close() }
        model.onOpenSettings = { [weak self] in
            self?.close()
            self?.onOpenSettings?()
        }
        model.onNeedsAccessibility = { [weak self] in self?.onNeedsAccessibility?() }
        if let onPinImage { model.onPinImage = onPinImage }
        if let onPinText { model.onPinText = onPinText }
        model.onOpenURL = { url in NSWorkspace.shared.open(url) }
        if let onCopyText { model.onCopyText = onCopyText }
        if let onAnnotateImage { model.onAnnotateImage = onAnnotateImage }
        if let onAnnotateSaved { model.onAnnotateSaved = onAnnotateSaved }
        let view = HistoryPanelView(model: model, isPaused: controller.isPaused, clock: clock)
        model.onEditText = { [weak view] text in view?.beginEditing(text) }
        model.onEditSnippet = { [weak view] snippet in view?.beginEditing(snippet: snippet) }
        model.onAddToSnippets = { [weak view] text in view?.offerToGroups(text) }
        self.view = view
        let panel = KeyablePanel(contentRect: NSRect(origin: .zero, size: view.frame.size),
                             styleMask: [.nonactivatingPanel, .titled, .fullSizeContentView],
                             backing: .buffered, defer: false)
        panel.titleVisibility = .hidden
        panel.titlebarAppearsTransparent = true
        panel.isFloatingPanel = true
        panel.level = .popUpMenu
        panel.hidesOnDeactivate = false
        // Kept out of screenshots, screen recordings and screen sharing: the history is private.
        panel.sharingType = .none
        panel.isReleasedWhenClosed = false
        panel.contentView = view
        panel.delegate = self
        let origin = offscreen ? NSPoint(x: -20_000, y: -20_000)
            : origin(for: panel.frame.size, statusButton: statusButton, settings: model.settings)
        panel.setFrameOrigin(origin)
        self.panel = panel
        self.model = model
        panel.makeKeyAndOrderFront(nil)
        view.focusSearch()
        installKeyMonitor()
    }

    /// Shows the history again when it changed while the panel is open (items from other devices).
    func refreshIfShown() {
        model?.refresh()
    }

    /// Takes saved settings into the open panel's view model.
    func settingsChanged() {
        model?.reloadSettings()
    }

    func close() {
        if let panel { lastOrigin = panel.frame.origin }
        if let keyMonitor { NSEvent.removeMonitor(keyMonitor) }
        keyMonitor = nil
        panel?.orderOut(nil)
        panel?.contentView = nil
        panel = nil
        // Drop the view model with its previews, thumbnails and cached payloads.
        model = nil
        view = nil
        onClosed?()
    }

    /// Types `text` into the search field (scripted measurements only).
    func scriptSearch(_ text: String) {
        model?.query = text
    }

    /// Chooses the first result, copy only (scripted measurements only).
    func scriptChooseFirst() {
        guard let model, let first = model.items.first else { return }
        model.choose(first, copyOnly: true)
    }

    func windowDidResignKey(_ notification: Notification) {
        // A sheet on the panel (naming a snippet group) takes the keyboard for a moment.
        guard panel?.attachedSheet == nil else { return }
        close()
    }

    private func installKeyMonitor() {
        keyMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            guard let self, let model = self.model, event.window === self.panel else { return event }
            if let view = self.view, view.isEditing { return self.editingKey(event, view: view) ? nil : event }
            // While an input method is composing (pinyin not yet committed), its keys are its own:
            // Return commits the text and arrows choose a candidate instead of driving the list.
            if let editor = self.panel?.firstResponder as? NSTextInputClient, editor.hasMarkedText() { return event }
            guard let command = KeyCommand.from(keyCode: event.keyCode, modifiers: event.modifierFlags) else { return event }
            return model.perform(command, nowMs: self.clock.nowMs()) ? nil : event
        }
    }

    /// Keys while a text is edited: ⌘⏎ pastes, ⌥⌘⏎ copies, Esc goes back; the rest is typing.
    private func editingKey(_ event: NSEvent, view: HistoryPanelView) -> Bool {
        if let editor = panel?.firstResponder as? NSTextInputClient, editor.hasMarkedText() { return false }
        let flags = event.modifierFlags.intersection(.shortcutRelevant)
        switch (event.keyCode, flags) {
        case (KeyCode.returnKey, .command), (KeyCode.enter, .command): view.finishEditing(copyOnly: false)
        case (KeyCode.returnKey, [.command, .option]), (KeyCode.enter, [.command, .option]):
            view.finishEditing(copyOnly: true)
        case (KeyCode.escape, []): view.endEditing()
        default: return false
        }
        return true
    }

    private func origin(for size: NSSize, statusButton: NSStatusBarButton?, settings: Settings?) -> NSPoint {
        let mouse = NSEvent.mouseLocation
        // The screen the panel opens on: the one with the menu icon or the last position when it
        // opens there, else the one with the pointer (not always the main screen).
        let anchor: CGRect?
        switch settings?.popupPosition ?? .cursor {
        case .menuIcon: anchor = statusButton?.window?.frame
        case .lastPosition: anchor = lastOrigin.map { CGRect(origin: $0, size: size) }
        case .cursor, .screenCenter: anchor = nil
        }
        let screen = (anchor.flatMap { NSScreen.mostOf($0) } ?? NSScreen.underPointer)?.visibleFrame
            ?? NSScreen.fallbackFrame
        let raw: NSPoint
        switch settings?.popupPosition ?? .cursor {
        case .cursor:
            raw = NSPoint(x: mouse.x, y: mouse.y - size.height)
        case .menuIcon:
            if let frame = statusButton?.window?.frame {
                raw = NSPoint(x: frame.minX, y: frame.minY - size.height)
            } else {
                raw = NSPoint(x: mouse.x, y: mouse.y - size.height)
            }
        case .screenCenter:
            raw = NSPoint(x: screen.midX - size.width / 2, y: screen.midY - size.height / 2)
        case .lastPosition:
            raw = lastOrigin ?? NSPoint(x: screen.midX - size.width / 2, y: screen.midY - size.height / 2)
        }
        let x = min(max(raw.x, screen.minX), screen.maxX - size.width)
        let y = min(max(raw.y, screen.minY), screen.maxY - size.height)
        return NSPoint(x: x, y: y)
    }
}
