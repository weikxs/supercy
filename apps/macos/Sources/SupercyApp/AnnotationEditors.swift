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
        open(png: imageData, scale: NSScreen.underPointer?.backingScaleFactor ?? 2)
    }

    /// Opens an edited image with its shapes, to change them again (FR-11.15).
    func open(saved: SavedAnnotation) {
        show(AnnotationEditor(saved: saved))
    }

    private func open(png: Data, scale: CGFloat) {
        show(AnnotationEditor(png: png, scale: scale))
    }

    private func show(_ editor: AnnotationEditor?) {
        guard let editor else {
            Alerts.inform(.editorOpenFailed)
            return
        }
        editor.delegate = self
        editors.append(editor)
        editor.show()
    }

    // MARK: AnnotationEditorDelegate

    func editor(_ editor: AnnotationEditor, copy png: Data, image: CGImage) {
        output.copyEdited(png, image: image, annotation: editor.savedSource())
    }

    func editor(_ editor: AnnotationEditor, save data: Data, image: CGImage, format: ExportImageFormat) {
        // The history keeps PNG: a PNG export is used as it is, a JPEG one is encoded again.
        let source = editor.savedSource()
        if case .png = format {
            output.recordEdited(png: data, image: image, annotation: source)
        } else {
            output.recordEdited(image, annotation: source)
        }
    }

    func editor(_ editor: AnnotationEditor, pin image: CGImage, scale: CGFloat) {
        pins.pinCentered(image, scale: scale)
        output.recordEdited(image, annotation: editor.savedSource())
    }

    func editor(_ editor: AnnotationEditor, copyTextIn image: CGImage) {
        output.copyText(in: image)
    }

    func editorDidClose(_ editor: AnnotationEditor) {
        editors.removeAll { $0 === editor }
        onClosed?()
    }
}
