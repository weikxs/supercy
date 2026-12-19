import AppKit
import UniformTypeIdentifiers

/// What the editor hands back: the exported image and the action asked for.
protocol AnnotationEditorDelegate: AnyObject {
    func editor(_ editor: AnnotationEditor, copy png: Data, image: CGImage)
    func editor(_ editor: AnnotationEditor, save data: Data, image: CGImage, format: ExportImageFormat)
    func editor(_ editor: AnnotationEditor, pin image: CGImage, scale: CGFloat)
    func editor(_ editor: AnnotationEditor, copyTextIn image: CGImage)
    func editorDidClose(_ editor: AnnotationEditor)
}

/// The annotation editor (M4-12): a toolbar of tools, colours, widths and actions over the canvas.
/// The document, the font and the window exist only while it is open (NFR-12).
final class AnnotationEditor: NSObject, NSWindowDelegate, AnnotationCanvasDelegate {
    weak var delegate: AnnotationEditorDelegate?
    private var window: KeyableWindow?
    private var canvas: AnnotationCanvasView?
    private var toolButtons: NSSegmentedControl?
    private var colorButtons: NSSegmentedControl?
    private var widthButtons: NSSegmentedControl?
    private var sizeButtons: NSPopUpButton?
    private var undoButton: NSButton?
    private var redoButton: NSButton?
    /// Copy Text, Pin, Save and Copy: off while an export runs.
    private var outputButtons: [NSButton] = []
    /// Whether the finished image is being made (off the main thread).
    private var isExporting = false
    /// Whether there are edits not yet copied, saved or pinned.
    private var hasUnsavedEdits = false
    private var keyMonitor: Any?
    private static let toolbarHeight: CGFloat = 44
    private static let minimumSize = NSSize(width: 760, height: 420)
    private static let jpegQuality: UInt8 = 90

    /// Opens an editor over `png` (taken at `scale` pixels per point); `nil` when it cannot be read.
    init?(png: Data, scale: CGFloat) {
        guard let document = try? AnnotationDocument.fromPng(png: png, scale: Float(scale)),
              let base = CaptureImage.decode(png) else { return nil }
        let font = AnnotationFont.load()
        if let font {
            do {
                try document.setFont(font: font.data, index: font.index)
            } catch {
                NSLog("Supercy: the annotation font could not be used: %@", SettingsModel.message(error))
            }
        }
        super.init()
        let canvas = AnnotationCanvasView(document: document, base: base, font: font)
        canvas.delegate = self
        self.canvas = canvas
        makeWindow(canvas: canvas, imagePixels: CGSize(width: base.width, height: base.height), scale: scale)
    }

    func show() {
        keyMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            guard let self, event.window === self.window else { return event }
            return self.handleKeyEquivalent(event) ? nil : event
        }
        NSApp.activate(ignoringOtherApps: true)
        window?.makeKeyAndOrderFront(nil)
        window?.makeFirstResponder(canvas)
    }

    // MARK: Window

    private func makeWindow(canvas: AnnotationCanvasView, imagePixels: CGSize, scale: CGFloat) {
        let visible = NSScreen.underPointer?.visibleFrame ?? NSScreen.fallbackFrame
        let natural = NSSize(width: imagePixels.width / scale + 32, height: imagePixels.height / scale + 32 + Self.toolbarHeight)
        let size = NSSize(width: min(max(natural.width, Self.minimumSize.width), visible.width * 0.9),
                          height: min(max(natural.height, Self.minimumSize.height), visible.height * 0.9))
        let frame = NSRect(x: visible.midX - size.width / 2, y: visible.midY - size.height / 2, width: size.width,
                           height: size.height)
        let window = KeyableWindow(contentRect: frame, styleMask: [.titled, .closable, .resizable, .miniaturizable],
                                  backing: .buffered, defer: false)
        window.title = L10n.text(.editorTitle)
        window.isReleasedWhenClosed = false
        window.minSize = Self.minimumSize
        window.delegate = self
        window.collectionBehavior = [.fullScreenAuxiliary]
        let content = NSView(frame: NSRect(origin: .zero, size: size))
        let toolbar = makeToolbar()
        toolbar.frame = NSRect(x: 0, y: size.height - Self.toolbarHeight, width: size.width, height: Self.toolbarHeight)
        toolbar.autoresizingMask = [.width, .minYMargin]
        canvas.frame = NSRect(x: 0, y: 0, width: size.width, height: size.height - Self.toolbarHeight)
        canvas.autoresizingMask = [.width, .height]
        content.addSubview(canvas)
        content.addSubview(toolbar)
        window.contentView = content
        self.window = window
        refreshControls()
    }

    private func makeToolbar() -> NSView {
        let bar = NSVisualEffectView()
        bar.material = .titlebar
        let tools = NSSegmentedControl(images: AnnotationTool.allCases.map { tool in
            let title = "\(L10n.text(tool.titleKey)) (\(tool.key.uppercased()))"
            return NSImage(systemSymbolName: tool.symbolName, accessibilityDescription: title) ?? NSImage()
        }, trackingMode: .selectOne, target: self, action: #selector(toolChosen(_:)))
        for (index, tool) in AnnotationTool.allCases.enumerated() {
            tools.setToolTip("\(L10n.text(tool.titleKey)) (\(tool.key.uppercased()))", forSegment: index)
        }
        let colors = NSSegmentedControl(images: AnnotationPalette.colors.map(Self.swatch), trackingMode: .selectOne,
                                        target: self, action: #selector(colorChosen(_:)))
        colors.setAccessibilityLabel(L10n.text(.color))
        let widths = NSSegmentedControl(labels: AnnotationPalette.widths.map { "\(Int($0))" }, trackingMode: .selectOne,
                                        target: self, action: #selector(widthChosen(_:)))
        widths.toolTip = L10n.text(.lineWidth)
        let sizes = NSPopUpButton(frame: .zero, pullsDown: false)
        sizes.addItems(withTitles: AnnotationPalette.fontSizes.map { "\(Int($0)) pt" })
        sizes.target = self
        sizes.action = #selector(sizeChosen(_:))
        sizes.toolTip = L10n.text(.textSize)
        let undo = symbolButton("arrow.uturn.backward", .undo, "⌘Z", #selector(undoClicked))
        let redo = symbolButton("arrow.uturn.forward", .redo, "⇧⌘Z", #selector(redoClicked))
        let actions = [
            symbolButton("text.viewfinder", .copyText, "⌘⇧C", #selector(copyTextClicked)),
            symbolButton("pin", .pinToScreen, "⌥T", #selector(pinClicked)),
            symbolButton("square.and.arrow.down", .save, "⌘S", #selector(saveClicked)),
            symbolButton("doc.on.doc", .copy, "⌘C", #selector(copyClicked)),
        ]
        let stack = NSStackView(views: [tools, colors, widths, sizes, undo, redo, NSView()] + actions)
        stack.orientation = .horizontal
        stack.spacing = 8
        stack.edgeInsets = NSEdgeInsets(top: 6, left: 10, bottom: 6, right: 10)
        stack.setHuggingPriority(.defaultLow, for: .horizontal)
        stack.translatesAutoresizingMaskIntoConstraints = false
        bar.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: bar.leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: bar.trailingAnchor),
            stack.centerYAnchor.constraint(equalTo: bar.centerYAnchor),
        ])
        toolButtons = tools
        colorButtons = colors
        widthButtons = widths
        sizeButtons = sizes
        undoButton = undo
        redoButton = redo
        outputButtons = actions
        return bar
    }

    private func symbolButton(_ symbol: String, _ title: L10nKey, _ shortcut: String, _ action: Selector) -> NSButton {
        let label = L10n.text(title).replacingOccurrences(of: "…", with: "")
        let button = NSButton(image: NSImage(systemSymbolName: symbol, accessibilityDescription: label) ?? NSImage(),
                              target: self, action: action)
        button.toolTip = "\(label) (\(shortcut))"
        button.setAccessibilityLabel(label)
        return button
    }

    /// A small round swatch of `color` for the colour buttons.
    private static func swatch(_ color: AnnotationColor) -> NSImage {
        NSImage(size: NSSize(width: 14, height: 14), flipped: false) { rect in
            let fill = NSColor(srgbRed: CGFloat(color.r) / 255, green: CGFloat(color.g) / 255,
                               blue: CGFloat(color.b) / 255, alpha: 1)
            fill.setFill()
            let circle = NSBezierPath(ovalIn: rect.insetBy(dx: 1, dy: 1))
            circle.fill()
            NSColor.separatorColor.setStroke()
            circle.stroke()
            return true
        }
    }

    private func refreshControls() {
        guard let canvas else { return }
        toolButtons?.selectedSegment = AnnotationTool.allCases.firstIndex(of: canvas.tool) ?? 0
        colorButtons?.selectedSegment = canvas.palette.colorIndex
        widthButtons?.selectedSegment = canvas.palette.widthIndex
        sizeButtons?.selectItem(at: canvas.palette.fontSizeIndex)
        undoButton?.isEnabled = canvas.document.canUndo()
        redoButton?.isEnabled = canvas.document.canRedo()
    }

    // MARK: Controls

    @objc private func toolChosen(_ sender: NSSegmentedControl) {
        guard AnnotationTool.allCases.indices.contains(sender.selectedSegment) else { return }
        canvas?.tool = AnnotationTool.allCases[sender.selectedSegment]
        window?.makeFirstResponder(canvas)
    }

    @objc private func colorChosen(_ sender: NSSegmentedControl) {
        canvas?.palette.colorIndex = sender.selectedSegment
        canvas?.paletteChanged()
    }

    @objc private func widthChosen(_ sender: NSSegmentedControl) {
        canvas?.palette.widthIndex = sender.selectedSegment
        canvas?.paletteChanged()
    }

    @objc private func sizeChosen(_ sender: NSPopUpButton) {
        canvas?.palette.fontSizeIndex = sender.indexOfSelectedItem
        canvas?.paletteChanged()
    }

    @objc private func undoClicked() { canvas?.undo() }
    @objc private func redoClicked() { canvas?.redo() }

    // MARK: Output

    /// Makes the finished image (shapes composited, cropped) off the main thread, then hands
    /// it, encoded and as a bitmap, to `completion` on the main thread while the editor is open.
    /// The output actions are off meanwhile; a failure is shown instead.
    private func export(_ format: ExportImageFormat = .png,
                        then completion: @escaping (_ data: Data, _ image: CGImage) -> Void) {
        guard let canvas, !isExporting else { return }
        canvas.finishTextEditing()
        let document = canvas.document
        setExporting(true)
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result { () throws -> (Data, CGImage) in
                let data = try document.export(format: format)
                guard let image = CaptureImage.decode(data) else { throw CocoaError(.fileReadCorruptFile) }
                return (data, image)
            }
            DispatchQueue.main.async { [weak self] in
                guard let self, self.window != nil else { return }
                self.setExporting(false)
                switch result {
                case let .success((data, image)):
                    completion(data, image)
                case let .failure(error):
                    NSLog("Supercy: exporting an annotated image failed: %@", SettingsModel.message(error))
                    self.showExportFailure()
                }
            }
        }
    }

    private func setExporting(_ exporting: Bool) {
        isExporting = exporting
        for button in outputButtons { button.isEnabled = !exporting }
    }

    @objc private func copyClicked() {
        export { [weak self] data, image in
            guard let self else { return }
            self.hasUnsavedEdits = false
            self.delegate?.editor(self, copy: data, image: image)
            self.close()
        }
    }

    @objc private func saveClicked() {
        guard let canvas, !isExporting else { return }
        canvas.finishTextEditing()
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.png, .jpeg]
        panel.canCreateDirectories = true
        panel.isExtensionHidden = false
        panel.nameFieldStringValue = CaptureFileName.name(for: Date())
        guard let window else { return }
        panel.beginSheetModal(for: window) { [weak self] response in
            guard let self, response == .OK, let url = panel.url else { return }
            let jpeg = ["jpg", "jpeg"].contains(url.pathExtension.lowercased())
            let format: ExportImageFormat = jpeg ? .jpeg(quality: Self.jpegQuality) : .png
            self.export(format) { [weak self] data, image in
                guard let self else { return }
                do {
                    try data.write(to: url, options: .atomic)
                    self.hasUnsavedEdits = false
                    self.delegate?.editor(self, save: data, image: image, format: format)
                } catch {
                    let alert = NSAlert()
                    alert.messageText = L10n.text(.saveFailed)
                    alert.informativeText = error.localizedDescription
                    alert.beginSheetModal(for: window)
                }
            }
        }
    }

    @objc private func pinClicked() {
        guard let canvas else { return }
        let scale = CGFloat(canvas.document.imageScale())
        export { [weak self] _, image in
            guard let self else { return }
            self.hasUnsavedEdits = false
            self.delegate?.editor(self, pin: image, scale: scale)
            self.close()
        }
    }

    @objc private func copyTextClicked() {
        export { [weak self] _, image in
            guard let self else { return }
            self.delegate?.editor(self, copyTextIn: image)
        }
    }


    private func showExportFailure() {
        let alert = NSAlert()
        alert.messageText = L10n.text(.exportFailed)
        if let window { alert.beginSheetModal(for: window) } else { alert.runModal() }
    }

    // MARK: Keys (the window's own; the canvas handles tools, arrows and delete)

    /// Handles the editor's key equivalents; returns whether `event` was used.
    private func handleKeyEquivalent(_ event: NSEvent) -> Bool {
        guard let canvas, !canvas.isEditingText || event.modifierFlags.contains(.command) else { return false }
        let flags = event.modifierFlags.intersection([.command, .option, .shift, .control])
        switch (event.keyCode, flags) {
        case (6, .command): canvas.undo() // ⌘Z
        case (6, [.command, .shift]): canvas.redo() // ⇧⌘Z
        case (8, .command): if !canvas.isEditingText { copyClicked() } else { return false } // ⌘C
        case (8, [.command, .shift]): copyTextClicked() // ⌘⇧C
        case (1, .command): saveClicked() // ⌘S
        case (0, .command): if !canvas.isEditingText { canvas.selectAll() } else { return false } // ⌘A
        case (17, .option): pinClicked() // ⌥T
        case (13, .command): window?.performClose(nil) // ⌘W
        case (53, []): // Esc: first the selection, then the window
            if canvas.selection.isEmpty { window?.performClose(nil) } else { canvas.clearSelection() }
        default: return false
        }
        refreshControls()
        return true
    }

    // MARK: AnnotationCanvasDelegate

    func canvasDidChange(_ canvas: AnnotationCanvasView) {
        hasUnsavedEdits = true
        refreshControls()
    }

    func canvasSelectionDidChange(_ canvas: AnnotationCanvasView) {
        refreshControls()
    }

    // MARK: Closing

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        canvas?.finishTextEditing()
        guard hasUnsavedEdits else { return true }
        let alert = NSAlert()
        alert.messageText = L10n.text(.discardChangesTitle)
        alert.addButton(withTitle: L10n.text(.keepEditing))
        alert.addButton(withTitle: L10n.text(.discard))
        alert.beginSheetModal(for: sender) { [weak self] response in
            guard response == .alertSecondButtonReturn else { return }
            self?.hasUnsavedEdits = false
            self?.close()
        }
        return false
    }

    func windowWillClose(_ notification: Notification) {
        release()
    }

    func close() {
        window?.close()
    }

    private func release() {
        guard window != nil else { return }
        if let keyMonitor { NSEvent.removeMonitor(keyMonitor) }
        keyMonitor = nil
        window?.delegate = nil
        window?.contentView = nil
        window = nil
        canvas = nil
        delegate?.editorDidClose(self)
    }
}
