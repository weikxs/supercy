import AppKit

/// The open annotation editors (several may be open) and where their results go: the
/// pasteboard and the history as a new item, a file, or a pin. Holds nothing while none is open.
final class AnnotationEditors: AnnotationEditorDelegate {
    private let output: CaptureOutput
    private let pins: PinsController
    private var editors: [AnnotationEditor] = []
    /// Called after an editor closed (to hand its memory back).
    var onClosed: (() -> Void)?

    init(output: CaptureOutput, pins: PinsController) {
        self.output = output
        self.pins = pins
    }

    /// Opens a bitmap (a screenshot or a pin) taken at `scale` pixels per point.
    func open(_ image: CGImage, scale: CGFloat) {
        DispatchQueue.global(qos: .userInitiated).async {
            let png = CaptureImage.png(image)
            DispatchQueue.main.async { [weak self] in
                guard let png else { return }
                self?.open(png: png, scale: scale)
            }
        }
    }

    /// Opens an encoded image from the history, at the scale of the screen with the pointer.
    func open(imageData: Data) {
        let mouse = NSEvent.mouseLocation
        let screen = NSScreen.screens.first { NSMouseInRect(mouse, $0.frame, false) } ?? NSScreen.main
        open(png: imageData, scale: screen?.backingScaleFactor ?? 2)
    }

    private func open(png: Data, scale: CGFloat) {
        guard let editor = AnnotationEditor(png: png, scale: scale) else {
            let alert = NSAlert()
            alert.messageText = L10n.text(.editorOpenFailed)
            NSApp.activate(ignoringOtherApps: true)
            alert.runModal()
            return
        }
        editor.delegate = self
        editors.append(editor)
        editor.show()
    }

    // MARK: AnnotationEditorDelegate

    func editor(_ editor: AnnotationEditor, copy png: Data, image: CGImage) {
        output.copyEdited(png, image: image)
    }

    func editor(_ editor: AnnotationEditor, save data: Data, image: CGImage, format: ExportImageFormat) {
        output.recordEdited(image)
    }

    func editor(_ editor: AnnotationEditor, pin image: CGImage, scale: CGFloat) {
        let mouse = NSEvent.mouseLocation
        let screen = NSScreen.screens.first { NSMouseInRect(mouse, $0.frame, false) } ?? NSScreen.main
        let visible = screen?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1440, height: 900)
        let size = PinMetrics.size(pixels: CGSize(width: image.width, height: image.height), scale: scale, zoom: 1)
        let frame = CGRect(x: visible.midX - size.width / 2, y: visible.midY - size.height / 2, width: size.width,
                           height: size.height)
        pins.pin(image, scale: scale, frame: frame)
        output.recordEdited(image)
    }

    func editor(_ editor: AnnotationEditor, copyTextIn image: CGImage) {
        output.copyText(in: image)
    }

    func editorDidClose(_ editor: AnnotationEditor) {
        editors.removeAll { $0 === editor }
        onClosed?()
    }
}
