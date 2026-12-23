import AppKit
import UniformTypeIdentifiers

/// Where a finished screenshot goes: the pasteboard, a file, a pin — and, once, the history.
final class CaptureOutput {
    private let controller: ClipboardController
    private let pins: PinsController
    /// The folder of the last save, this session only (no core setting yet).
    private var saveDirectory: URL?
    private var savePanel: NSSavePanel?
    /// Whether screenshots leave the desktop icons out (FR-10.12).
    var hidesDesktopIcons: Bool {
        (try? controller.engine.settings())?.hideDesktopIcons ?? false
    }

    /// What ⏎ does after choosing an area (FR-10.11).
    var returnAction: CaptureAction {
        switch (try? controller.engine.settings())?.captureDefault ?? .copy {
        case .copy: return .copy
        case .annotate: return .edit
        case .pin: return .pin
        }
    }

    /// Opens the editor on a screenshot (set by the owner of the editors).
    var onEdit: ((CGImage, CGFloat) -> Void)?
    /// Text Supercy copies (a picked colour, recognized text) is recorded as copied from Supercy.
    private static let source = SourceApp(bundleId: Bundle.main.bundleIdentifier ?? "io.github.weikxs.Supercy",
                                          name: "Supercy")

    init(controller: ClipboardController, pins: PinsController) {
        self.controller = controller
        self.pins = pins
    }

    /// Delivers a screenshot: `frame` is where it was on screen (AppKit coordinates), `scale`
    /// its pixels per point. Every action also records it in the history once.
    func deliver(_ image: CGImage, action: CaptureAction, frame: CGRect, scale: CGFloat) {
        switch action {
        case .copy: copy(image)
        case .save: save(image, record: true)
        case .pin:
            pins.pin(image, scale: scale, frame: frame)
            encode(image) { [weak self] encoded in self?.record(encoded, of: image, copy: false) }
        case .copyText: copyText(in: image)
        case .edit: onEdit?(image, scale)
        }
    }

    /// Copies the text in `image` (FR-14), read on this Mac; says so when there is none.
    func copyText(in image: CGImage) {
        TextRecognizer.recognize(image) { [weak self] text in self?.copyRecognized(text) }
    }

    /// Copies the text in an encoded image (a history item).
    func copyText(inImageData data: Data) {
        TextRecognizer.recognize(imageData: data) { [weak self] text in self?.copyRecognized(text) }
    }

    private func copyRecognized(_ text: String?) {
        guard let text, !text.isEmpty else {
            Alerts.inform(.noTextFound)
            return
        }
        copy(text: text)
    }

    /// Copies `image` to the pasteboard (and the history).
    func copy(_ image: CGImage) {
        encode(image) { [weak self] encoded in self?.record(encoded, of: image, copy: true) }
    }

    /// Copies text (a picked colour, recognized text) and records it like any copy.
    func copy(text: String) {
        controller.record(items: [[PasteboardEntry(type: PasteboardType.plainText, data: Data(text.utf8))]],
                          source: Self.source, copy: true)
    }

    /// Asks where to save `image` as PNG, starting in the last folder or the Desktop.
    func save(_ image: CGImage, record: Bool = false) {
        savePanel?.cancel(nil)
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.png]
        panel.canCreateDirectories = true
        panel.isExtensionHidden = false
        let directory = saveDirectory ?? FileManager.default.urls(for: .desktopDirectory, in: .userDomainMask).first
        panel.directoryURL = directory
        let name = CaptureFileName.name(for: Date())
        panel.nameFieldStringValue = directory.map { folder in
            CaptureFileName.unique(name) { FileManager.default.fileExists(atPath: folder.appendingPathComponent($0).path) }
        } ?? name
        panel.level = .modalPanel
        savePanel = panel
        NSApp.activate(ignoringOtherApps: true)
        panel.begin { [weak self] response in
            // Cancelling an older panel for a new one ends it here too: keep the new one.
            if self?.savePanel === panel { self?.savePanel = nil }
            guard response == .OK, let url = panel.url else { return }
            self?.saveDirectory = url.deletingLastPathComponent()
            self?.encode(image) { encoded in self?.write(encoded, of: image, to: url, record: record) }
        }
    }

    private func write(_ encoded: Encoded?, of image: CGImage, to url: URL, record: Bool) {
        do {
            guard let encoded else { throw CocoaError(.fileWriteUnknown) }
            try encoded.png.write(to: url, options: .atomic)
            if record { self.record(encoded, of: image, copy: false) }
        } catch {
            NSLog("Supercy: saving a screenshot failed: %@", error.localizedDescription)
            Alerts.inform(.saveFailed, detail: error.localizedDescription)
        }
    }

    /// Records a screenshot through the core's screenshot path (kept while paused, up to 20 MB).
    private func record(_ encoded: Encoded?, of image: CGImage, copy: Bool, origin: ImageOrigin = .screenshot,
                        annotation: SavedAnnotation? = nil) {
        guard let encoded else { return }
        controller.recordImage(png: encoded.png, width: image.width, height: image.height, origin: origin, copy: copy,
                               thumbnail: encoded.thumbnail, annotation: annotation)
    }

    // MARK: Edited images

    /// Copies an image exported from the editor; it goes into the history as a new item (FR-11.14).
    func copyEdited(_ png: Data, image: CGImage, annotation: SavedAnnotation?) {
        thumbnail(of: png) { [weak self] encoded in
            self?.record(encoded, of: image, copy: true, origin: .edited, annotation: annotation)
        }
    }

    /// Records an image the editor saved as PNG.
    func recordEdited(png: Data, image: CGImage, annotation: SavedAnnotation?) {
        thumbnail(of: png) { [weak self] encoded in
            self?.record(encoded, of: image, copy: false, origin: .edited, annotation: annotation)
        }
    }

    /// Records an image the editor saved to a file or pinned (always as PNG in the history).
    func recordEdited(_ image: CGImage, annotation: SavedAnnotation?) {
        encode(image) { [weak self] encoded in
            self?.record(encoded, of: image, copy: false, origin: .edited, annotation: annotation)
        }
    }

    /// An image as the history keeps it: PNG and the small PNG listed for it.
    private typealias Encoded = (png: Data, thumbnail: Data?)

    /// Encodes PNG and its thumbnail off the main thread (a 5K screenshot takes a moment),
    /// then calls back on it.
    private func encode(_ image: CGImage, completion: @escaping (Encoded?) -> Void) {
        DispatchQueue.global(qos: .userInitiated).async {
            let encoded: Encoded? = CaptureImage.png(image).map { png in
                (png: png, thumbnail: ClipboardController.thumbnail(ofPNG: png))
            }
            DispatchQueue.main.async { completion(encoded) }
        }
    }

    /// Makes the thumbnail of an encoded PNG off the main thread, then calls back on it.
    private func thumbnail(of png: Data, completion: @escaping (Encoded) -> Void) {
        DispatchQueue.global(qos: .userInitiated).async {
            let thumbnail = ClipboardController.thumbnail(ofPNG: png)
            DispatchQueue.main.async { completion((png, thumbnail)) }
        }
    }
}
