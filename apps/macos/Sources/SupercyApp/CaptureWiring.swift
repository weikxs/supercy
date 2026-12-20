import AppKit

/// Screenshots, pins and the annotation editor, wired to the clipboard, the history panel and
/// the menu. Small objects only; windows and images exist only while in use.
struct CaptureWiring {
    let capture: CaptureCoordinator
    let editors: AnnotationEditors

    /// `onPinsChanged` is called when the open pins change, to keep them for the next start.
    init(controller: ClipboardController, panel: HistoryPanelController, statusItem: StatusItemController,
         onPinsChanged: @escaping () -> Void) {
        let pins = PinsController()
        let output = CaptureOutput(controller: controller, pins: pins)
        pins.onCopy = { [weak output] image in output?.copy(image) }
        pins.onSave = { [weak output] image in output?.save(image) }
        pins.onCopyText = { [weak output] image in output?.copyText(in: image) }
        pins.onClosed = { AppDelegate.releaseFreedMemory() }
        pins.onChanged = onPinsChanged
        do {
            if let saved = try controller.engine.savedPins() { pins.restore(saved) }
        } catch {
            NSLog("Supercy: the saved pins could not be read: %@", SettingsModel.message(error))
        }
        let editors = AnnotationEditors(output: output, pins: pins)
        editors.onClosed = { AppDelegate.releaseFreedMemory() }
        output.onEdit = { [weak editors] image, scale in editors?.open(image, scale: scale) }
        pins.onAnnotate = { [weak editors] image, scale in editors?.open(image, scale: scale) }
        panel.onAnnotateImage = { [weak editors] data in editors?.open(imageData: data) }
        panel.onAnnotateSaved = { [weak editors] saved in editors?.open(saved: saved) }
        let capture = CaptureCoordinator(output: output, pins: pins)
        capture.onFinished = { AppDelegate.releaseFreedMemory() }
        panel.onPinImage = { [weak pins] data in pins?.pin(imageData: data) }
        panel.onPinText = { [weak pins] text in pins?.pin(text: text) }
        panel.onCopyText = { [weak output] data in output?.copyText(inImageData: data) }
        statusItem.capture = capture
        self.capture = capture
        self.editors = editors
    }
}
