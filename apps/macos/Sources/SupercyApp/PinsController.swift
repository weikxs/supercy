import AppKit

/// The images pinned to the screen. Several can be open; each is independent. They come back
/// after a restart only when the setting asks for it (FR-13.10).
final class PinsController: PinWindowDelegate {
    private var pins: [PinWindow] = []
    /// Copy and save are the capture output's (pasteboard, history, save panel).
    var onCopy: ((CGImage) -> Void)?
    var onCopyText: ((CGImage) -> Void)?
    /// Opens the editor on a pin's image (taken at the given pixels per point).
    var onAnnotate: ((CGImage, CGFloat) -> Void)?
    var onSave: ((CGImage) -> Void)?
    /// Called after a pin closed (to hand its memory back).
    var onClosed: (() -> Void)?
    /// Called after a pin was added or closed, to keep the pins for the next start.
    var onChanged: (() -> Void)?

    var count: Int { pins.count }

    /// Whether any pin lets clicks through (the menu bar menu turns it off again).
    var isAnyClickThrough: Bool { pins.contains { $0.isClickThrough } }

    func setClickThrough(_ on: Bool) {
        pins.forEach { $0.setClickThrough(on) }
    }

    /// Pins `image` (taken at `scale` pixels per point) where `frame` (AppKit coordinates) is,
    /// keeping no more pixels than the screen there shows at 100 %.
    func pin(_ image: CGImage, scale: CGFloat, frame: CGRect) {
        let screen = NSScreen.mostOf(frame)
        let screenScale = screen?.backingScaleFactor ?? scale
        let kept = PinMetrics.keptPixels(pixels: CGSize(width: image.width, height: image.height), imageScale: scale,
                                         screenScale: screenScale)
        guard let bitmap = CaptureImage.fitting(image, maxWidth: Int(kept.width), maxHeight: Int(kept.height)) else {
            return
        }
        let pinScale = scale * CGFloat(bitmap.width) / CGFloat(max(image.width, 1))
        let pin = PinWindow(image: bitmap, scale: pinScale, frame: frame)
        pin.delegate = self
        pins.append(pin)
        onChanged?()
    }

    /// What is kept of an open pin; read on the main thread, encoded on any.
    private struct Kept {
        let image: CGImage
        let frame: CGRect
        let scale: CGFloat
        let zoom: CGFloat
        let opacity: CGFloat
    }

    private var kept: [Kept] {
        pins.compactMap { pin in
            guard let image = pin.image, let frame = pin.frame else { return nil }
            return Kept(image: image, frame: frame, scale: pin.scale, zoom: pin.zoom, opacity: pin.opacity)
        }
    }

    private static func encode(_ kept: [Kept]) -> Data? {
        let saved = kept.compactMap { pin -> PinArchive.Pin? in
            guard let png = CaptureImage.png(pin.image) else { return nil }
            return PinArchive.Pin(png: png, frame: pin.frame, scale: pin.scale, zoom: pin.zoom, opacity: pin.opacity)
        }
        return saved.isEmpty ? nil : PinArchive.encode(saved)
    }

    /// The open pins as an archive (FR-13.10); encodes on the calling thread (when quitting).
    func archive() -> Data? {
        Self.encode(kept)
    }

    /// The open pins as an archive, encoded off the main thread; `completion` runs on it.
    func archive(completion: @escaping (Data?) -> Void) {
        let kept = kept
        DispatchQueue.global(qos: .utility).async {
            let data = Self.encode(kept)
            DispatchQueue.main.async { completion(data) }
        }
    }

    /// Opens the pins of an archive where they were, with their zoom and opacity.
    func restore(_ data: Data) {
        for saved in PinArchive.decode(data) {
            guard let image = saved.image else { continue }
            let frame = Self.onScreen(saved.frame)
            let pin = PinWindow(image: image, scale: saved.scale, frame: frame)
            pin.delegate = self
            pins.append(pin)
            pin.setZoom(saved.zoom, anchor: CGPoint(x: frame.minX, y: frame.maxY))
            pin.setOpacity(saved.opacity)
        }
    }

    /// A saved frame moved onto a screen when its display is gone (or was rearranged).
    private static func onScreen(_ frame: CGRect) -> CGRect {
        if NSScreen.screens.contains(where: { $0.visibleFrame.intersects(frame) }) { return frame }
        let visible = NSScreen.main?.visibleFrame ?? NSScreen.fallbackFrame
        return CGRect(x: visible.midX - frame.width / 2, y: visible.midY - frame.height / 2,
                      width: frame.width, height: frame.height)
    }

    /// Pins a text item as a card in the middle of the screen with the pointer (FR-13.2).
    func pin(text: String) {
        guard let screen = NSScreen.underPointer,
              let card = TextCard.image(for: text, scale: screen.backingScaleFactor) else { return }
        pinCentered(card)
    }

    /// Pins an encoded image (a history item) in the middle of the screen with the pointer, at
    /// one image pixel per screen pixel, smaller if it would not fit.
    func pin(imageData: Data) {
        guard let decoded = CaptureImage.decode(imageData) else { return }
        pinCentered(decoded)
    }

    /// Pins `decoded` in the middle of the screen with the pointer, taken at `scale` pixels per
    /// point (the screen's when not given), made smaller if it would not fit there.
    func pinCentered(_ decoded: CGImage, scale imageScale: CGFloat? = nil) {
        guard let screen = NSScreen.underPointer else { return }
        let scale = imageScale ?? screen.backingScaleFactor
        let visible = screen.visibleFrame
        guard let image = CaptureImage.fitting(decoded, maxWidth: Int(visible.width * scale),
                                               maxHeight: Int(visible.height * scale)) else { return }
        let size = PinMetrics.size(pixels: CGSize(width: image.width, height: image.height), scale: scale, zoom: 1)
        let frame = CGRect(x: visible.midX - size.width / 2, y: visible.midY - size.height / 2,
                           width: size.width, height: size.height)
        pin(image, scale: scale, frame: frame)
    }

    func closeAll() {
        // One change for all of them, not one per pin.
        let closing = pins
        pins = []
        closing.forEach { $0.close() }
        onClosed?()
        onChanged?()
    }

    // MARK: PinWindowDelegate

    func pinWantsCopy(_ pin: PinWindow) {
        if let image = pin.image { onCopy?(image) }
    }

    func pinWantsCopyText(_ pin: PinWindow) {
        if let image = pin.image { onCopyText?(image) }
    }

    func pinWantsAnnotate(_ pin: PinWindow) {
        if let image = pin.image { onAnnotate?(image, pin.scale) }
    }

    func pinWantsSave(_ pin: PinWindow) {
        if let image = pin.image { onSave?(image) }
    }

    func pinDidClose(_ pin: PinWindow) {
        guard pins.contains(where: { $0 === pin }) else { return }
        pins.removeAll { $0 === pin }
        onClosed?()
        onChanged?()
    }

    func pinWantsCloseAll(_ pin: PinWindow) {
        closeAll()
    }
}
