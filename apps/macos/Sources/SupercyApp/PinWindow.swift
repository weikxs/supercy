import AppKit
import QuartzCore

/// A panel that takes the keyboard without activating Supercy.
/// What a pin asks of its owner.
protocol PinWindowDelegate: AnyObject {
    func pinWantsCopy(_ pin: PinWindow)
    func pinWantsCopyText(_ pin: PinWindow)
    func pinWantsAnnotate(_ pin: PinWindow)
    func pinWantsSave(_ pin: PinWindow)
    func pinDidClose(_ pin: PinWindow)
    func pinWantsCloseAll(_ pin: PinWindow)
}

/// One image pinned to the screen: floating, borderless, dragged by its body. Scroll or pinch
/// to zoom, ⌥-scroll for opacity, double-click or Esc to close, right-click for the menu. It
/// keeps only its bitmap at display size (NFR-14), released when it closes.
final class PinWindow: NSObject {
    /// The pinned bitmap; `nil` once closed.
    private(set) var image: CGImage?
    /// Image pixels per point at 100 %.
    let scale: CGFloat
    private(set) var zoom: CGFloat = 1
    private(set) var opacity: CGFloat = 1
    weak var delegate: PinWindowDelegate?
    private var panel: KeyablePanel?
    private static let opacities: [CGFloat] = [1, 0.8, 0.6, 0.4, 0.2]

    /// Shows `image` (taken at `scale` pixels per point) with its top-left corner where
    /// `frame` (AppKit coordinates) has it.
    init(image: CGImage, scale: CGFloat, frame: CGRect) {
        self.image = image
        self.scale = scale
        super.init()
        let size = PinMetrics.size(pixels: CGSize(width: image.width, height: image.height), scale: scale, zoom: 1)
        let rect = CGRect(x: frame.minX, y: frame.maxY - size.height, width: size.width, height: size.height)
        let panel = KeyablePanel(contentRect: rect, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered,
                             defer: false)
        panel.level = .floating
        panel.isFloatingPanel = true
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        panel.hasShadow = true
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.animationBehavior = .none
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        let view = PinView(frame: NSRect(origin: .zero, size: rect.size))
        view.pin = self
        view.needsDisplay = true
        panel.contentView = view
        self.panel = panel
        panel.orderFrontRegardless()
    }

    var isClickThrough: Bool { panel?.ignoresMouseEvents ?? false }

    /// Where the pin is now, in AppKit screen coordinates.
    var frame: CGRect? { panel?.frame }

    func setClickThrough(_ on: Bool) {
        panel?.ignoresMouseEvents = on
    }

    func close() {
        guard let panel else { return }
        image = nil
        panel.contentView?.layer?.contents = nil
        panel.orderOut(nil)
        panel.contentView = nil
        panel.close()
        self.panel = nil
        delegate?.pinDidClose(self)
    }

    // MARK: Rotation, zoom and opacity

    /// Turns the pin by 90°, clockwise for `quarterTurns` > 0, keeping its top-left corner (FR-13.5).
    func rotate(quarterTurns: Int) {
        guard let panel, let current = image, let turned = CaptureImage.rotated(current, quarterTurns: quarterTurns)
        else { return }
        image = turned
        let frame = panel.frame
        let size = PinMetrics.size(pixels: CGSize(width: turned.width, height: turned.height), scale: scale, zoom: zoom)
        panel.setFrame(CGRect(x: frame.minX, y: frame.maxY - size.height, width: size.width, height: size.height),
                       display: true)
        panel.contentView?.needsDisplay = true
    }

    func setZoom(_ newZoom: CGFloat, anchor: CGPoint? = nil) {
        guard let panel, let image else { return }
        let clamped = PinMetrics.clampedZoom(newZoom)
        guard clamped != zoom else { return }
        let frame = panel.frame
        let size = PinMetrics.size(pixels: CGSize(width: image.width, height: image.height), scale: scale, zoom: clamped)
        let point = anchor ?? CGPoint(x: frame.minX, y: frame.maxY)
        var next = PinMetrics.zoomedFrame(frame, anchor: point, from: zoom, to: clamped)
        next.size = size
        zoom = clamped
        panel.setFrame(next, display: true)
    }

    func setOpacity(_ value: CGFloat) {
        opacity = PinMetrics.clampedOpacity(value)
        panel?.alphaValue = opacity
    }

    fileprivate func scrolled(_ event: NSEvent) {
        let delta = event.hasPreciseScrollingDeltas ? event.scrollingDeltaY : event.scrollingDeltaY * 10
        if event.modifierFlags.contains(.option) {
            setOpacity(PinMetrics.opacity(opacity, scrolledBy: delta))
        } else {
            setZoom(PinMetrics.zoom(zoom, scrolledBy: delta), anchor: NSEvent.mouseLocation)
        }
    }

    fileprivate func pinched(_ event: NSEvent) {
        setZoom(PinMetrics.zoom(zoom, pinchedBy: event.magnification), anchor: NSEvent.mouseLocation)
    }

    // MARK: Menu

    fileprivate func menu() -> NSMenu {
        let menu = NSMenu()
        menu.addItem(NSMenuItem(.copy, action: #selector(copyImage), target: self))
        menu.addItem(NSMenuItem(.copyText, action: #selector(copyText), target: self))
        menu.addItem(NSMenuItem(.annotate, action: #selector(annotate), target: self))
        menu.addItem(NSMenuItem(.save, action: #selector(saveImage), target: self))
        menu.addItem(.separator())
        menu.addItem(NSMenuItem(.actualSize, action: #selector(actualSize), target: self))
        menu.addItem(NSMenuItem(.rotateRight, action: #selector(rotateRight), target: self))
        menu.addItem(NSMenuItem(.rotateLeft, action: #selector(rotateLeft), target: self))
        let opacityItem = NSMenuItem(title: L10n.text(.opacity), action: nil, keyEquivalent: "")
        let opacityMenu = NSMenu()
        for value in Self.opacities {
            let entry = NSMenuItem(title: PinMetrics.percent(value), action: #selector(chooseOpacity(_:)), keyEquivalent: "")
            entry.target = self
            entry.representedObject = NSNumber(value: Double(value))
            entry.state = abs(opacity - value) < 0.01 ? .on : .off
            opacityMenu.addItem(entry)
        }
        opacityItem.submenu = opacityMenu
        menu.addItem(opacityItem)
        let through = NSMenuItem(.pinsClickThrough, action: #selector(clickThrough), target: self)
        menu.addItem(through)
        menu.addItem(.separator())
        menu.addItem(NSMenuItem(.closePin, action: #selector(closeClicked), target: self))
        menu.addItem(NSMenuItem(.closeAllPins, action: #selector(closeAll), target: self))
        return menu
    }

    @objc fileprivate func copyImage() { delegate?.pinWantsCopy(self) }
    @objc fileprivate func copyText() { delegate?.pinWantsCopyText(self) }
    @objc fileprivate func annotate() { delegate?.pinWantsAnnotate(self) }
    @objc fileprivate func saveImage() { delegate?.pinWantsSave(self) }
    @objc fileprivate func actualSize() { setZoom(1) }
    @objc fileprivate func rotateRight() { rotate(quarterTurns: 1) }
    @objc fileprivate func rotateLeft() { rotate(quarterTurns: -1) }
    @objc private func chooseOpacity(_ sender: NSMenuItem) {
        setOpacity(CGFloat((sender.representedObject as? NSNumber)?.doubleValue ?? 1))
    }
    @objc private func clickThrough() { setClickThrough(true) }
    @objc fileprivate func closeClicked() { close() }
    @objc private func closeAll() { delegate?.pinWantsCloseAll(self) }
}

/// The pin's content: the bitmap as a layer, scaled by the window size. ⌘-drag drops the image
/// into another app (FR-12.6); a plain drag moves the pin.
private final class PinView: NSView, NSDraggingSource, NSPasteboardItemDataProvider {
    weak var pin: PinWindow?
    /// The image being dragged out, encoded only when the drop asks for its PNG.
    private var draggedImage: CGImage?

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.contentsGravity = .resize
        layer?.magnificationFilter = .nearest
        layer?.borderWidth = 1
        layer?.borderColor = NSColor.black.withAlphaComponent(0.25).cgColor
        autoresizingMask = [.width, .height]
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    override var wantsUpdateLayer: Bool { true }

    override func updateLayer() {
        layer?.contents = pin?.image
    }
    override var acceptsFirstResponder: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func mouseDown(with event: NSEvent) {
        if event.clickCount == 2 {
            pin?.closeClicked()
            return
        }
        window?.makeKey()
        window?.makeFirstResponder(self)
        if event.modifierFlags.contains(.command) {
            dragImageOut(with: event)
        } else {
            window?.performDrag(with: event)
        }
    }

    private func dragImageOut(with event: NSEvent) {
        guard let image = pin?.image else { return }
        draggedImage = image
        let item = NSPasteboardItem()
        item.setDataProvider(self, forTypes: [.png])
        let dragging = NSDraggingItem(pasteboardWriter: item)
        dragging.setDraggingFrame(bounds, contents: NSImage(cgImage: image, size: bounds.size))
        beginDraggingSession(with: [dragging], event: event, source: self)
    }

    func draggingSession(_ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation {
        context == .outsideApplication ? .copy : []
    }

    func pasteboard(_ pasteboard: NSPasteboard?, item: NSPasteboardItem,
                    provideDataForType type: NSPasteboard.PasteboardType) {
        guard type == .png, let image = draggedImage, let png = CaptureImage.png(image) else { return }
        item.setData(png, forType: .png)
    }

    func pasteboardFinishedWithDataProvider(_ pasteboard: NSPasteboard) {
        draggedImage = nil
    }


    override func scrollWheel(with event: NSEvent) { pin?.scrolled(event) }
    override func magnify(with event: NSEvent) { pin?.pinched(event) }
    override func menu(for event: NSEvent) -> NSMenu? { pin?.menu() }

    override func keyDown(with event: NSEvent) {
        let flags = event.modifierFlags.intersection(.shortcutRelevant)
        switch (event.keyCode, flags) {
        case (KeyCode.escape, _), (KeyCode.w, .command): pin?.closeClicked()
        case (KeyCode.c, .command): pin?.copyImage()
        case (KeyCode.c, [.command, .shift]): pin?.copyText()
        case (KeyCode.e, .command): pin?.annotate()
        case (KeyCode.s, .command): pin?.saveImage()
        case (KeyCode.digit0, .command): pin?.actualSize()
        case (KeyCode.r, .command): pin?.rotateRight()
        case (KeyCode.r, [.command, .shift]): pin?.rotateLeft()
        default: super.keyDown(with: event)
        }
    }
}
