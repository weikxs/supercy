import AppKit
import SwiftUI
import XCTest

/// The README's screenshots: the app's real windows (history panel, settings, editor, a pin)
/// with demo data, rendered offscreen to PNG files. Runs only when SUPERCY_SCREENSHOTS_DIR names
/// the folder to write to (apps/macos/scripts/screenshots.sh); skipped otherwise. Nothing
/// reaches the system: an in-memory pasteboard and keystore and a temporary data folder.
///
/// Every window is written three ways, to choose from: `.png` (the window with its title bar),
/// `.content.png` (its content on the window background) and `.layer.png` (its layers).
final class ScreenshotTests: XCTestCase {
    private var folder: URL!

    private static let appearances: [(name: String, appearance: NSAppearance.Name)] = [
        ("light", .aqua), ("dark", .darkAqua),
    ]

    override func setUpWithError() throws {
        guard let path = ProcessInfo.processInfo.environment["SUPERCY_SCREENSHOTS_DIR"], !path.isEmpty else {
            throw XCTSkip("SUPERCY_SCREENSHOTS_DIR is not set")
        }
        folder = URL(fileURLWithPath: path, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        _ = NSApplication.shared
        NSApp.setActivationPolicy(.accessory)
        L10n.language = .english
    }

    override func tearDown() {
        NSApp?.appearance = nil
        super.tearDown()
    }

    func testHistoryPanel() throws {
        for (name, appearance) in Self.appearances {
            NSApp.appearance = NSAppearance(named: appearance)
            let rig = try Rig(self)
            try DemoContent.fill(rig)
            let panel = HistoryPanelController(controller: rig.controller, clock: rig.clock)
            panel.offscreen = true
            panel.show(near: nil)
            let window = try XCTUnwrap(NSApp.windows.first { $0.isVisible && $0.contentView is HistoryPanelView })
            // The panel closes when it loses the keyboard; here nothing should close it.
            window.delegate = nil
            let view = try XCTUnwrap(window.contentView as? HistoryPanelView)
            // The Chinese notes, so their lines show in the preview beside the list.
            view.model.selectedIndex = view.model.items.firstIndex { $0.preview.hasPrefix("会议") } ?? 0
            WindowRenderer.settle(1.5)
            try write(window, "macos-history-\(name)")
            view.searchField.stringValue = DemoContent.pinyinQuery
            panel.scriptSearch(DemoContent.pinyinQuery)
            WindowRenderer.settle()
            try write(window, "macos-history-search-\(name)")
            window.delegate = panel
            panel.close()
        }
    }

    func testSettingsGeneralTab() throws {
        for (name, appearance) in Self.appearances {
            NSApp.appearance = NSAppearance(named: appearance)
            let model = try SettingsModel(engine: try makeEngine(self), system: FakeSystem())
            let window = SettingsWindow.make()
            window.isReleasedWhenClosed = false
            // On screen and in front: the tabs are toolbar items, laid out only for a shown window.
            SettingsWindow.show(model, in: window, offscreen: false)
            WindowRenderer.settle(2)
            try write(window, "macos-settings-\(name)")
            window.orderOut(nil)
        }
    }

    func testSettingsDevicesTab() throws {
        for (name, appearance) in Self.appearances {
            NSApp.appearance = NSAppearance(named: appearance)
            let model = try SettingsModel(engine: try makeEngine(self), system: FakeSystem())
            model.update { $0.syncEnabled = true }
            let control = FakeSyncControl()
            control.overview = SyncDemo.overview(now: demoNow)
            let devices = DevicesViewModel(control: control, scheduler: ManualScheduler(), clock: ManualClock(demoNow),
                                           suggestedName: "Demo Mac")
            let window = SettingsWindow.make()
            window.isReleasedWhenClosed = false
            SettingsWindow.show(model, devices: devices, tab: .devices, in: window, offscreen: false)
            WindowRenderer.settle(2)
            try write(window, "macos-settings-devices-\(name)")
            window.orderOut(nil)
        }
    }

    func testPairingWindow() throws {
        for (name, appearance) in Self.appearances {
            NSApp.appearance = NSAppearance(named: appearance)
            let control = FakeSyncControl()
            control.overview = SyncDemo.overview(now: demoNow)
            let devices = DevicesViewModel(control: control, scheduler: ManualScheduler(), clock: ManualClock(demoNow),
                                           suggestedName: "Demo Mac")
            devices.addDevice()
            let invite = SyncDemo.invite
            control.pairing.invite = PairingState.Invite(qrText: invite.qrText, code: invite.code,
                                                         shortFingerprint: invite.shortFingerprint,
                                                         windowLabel: invite.windowLabel,
                                                         expiresAtMs: invite.expiresAtMs)
            control.pairing.peerConnected = true
            devices.pollPairing()
            let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 440, height: 300), styleMask: [.titled],
                                  backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.contentView = NSHostingView(rootView: PairingView(model: devices))
            window.center()
            window.orderFront(nil)
            WindowRenderer.settle(1)
            try write(window, "macos-pairing-\(name)")
            window.orderOut(nil)
        }
    }

    func testAnnotationEditor() throws {
        let png = try XCTUnwrap(DemoImage.png(width: DemoContent.imageWidth, height: DemoContent.imageHeight))
        let document = try AnnotationDocument.fromPng(png: png, scale: DemoContent.imageScale)
        // The text shape needs the font the editor uses.
        if let font = AnnotationFont.load() { try document.setFont(font: font.data, index: font.index) }
        for command in DemoContent.shapes { _ = try document.apply(command: command) }
        let saved = SavedAnnotation(basePng: png, scale: DemoContent.imageScale, document: try document.save())
        for (name, appearance) in Self.appearances {
            NSApp.appearance = NSAppearance(named: appearance)
            let editor = try XCTUnwrap(AnnotationEditor(saved: saved))
            let window = try XCTUnwrap(NSApp.windows.first { window in
                window.title == L10n.text(.editorTitle) && window.contentView?.subviews.contains { $0 is AnnotationCanvasView } == true
            })
            window.setFrameOrigin(NSPoint(x: -20_000, y: -20_000))
            window.orderFront(nil)
            WindowRenderer.settle(1)
            try write(window, "macos-editor-\(name)")
            editor.close()
        }
    }

    func testTextPin() throws {
        let pins = PinsController()
        pins.pin(text: DemoContent.cardText)
        let window = try XCTUnwrap(NSApp.windows.first { $0.isVisible && $0.styleMask.contains(.borderless) && $0 is KeyablePanel })
        WindowRenderer.settle()
        try write(window, "macos-pin")
        window.orderOut(nil)
    }

    /// Writes the window in each of the three ways (those that could be drawn).
    private func write(_ window: NSWindow, _ name: String) throws {
        let versions: [(suffix: String, png: Data?)] = [
            ("", WindowRenderer.framePNG(of: window)),
            (".content", WindowRenderer.contentPNG(of: window)),
            (".layer", WindowRenderer.layerPNG(of: window)),
        ]
        var written = 0
        for (suffix, png) in versions {
            guard let png else { continue }
            try png.write(to: folder.appendingPathComponent("\(name)\(suffix).png"))
            written += 1
        }
        XCTAssertGreaterThan(written, 0, "\(name) could not be drawn")
    }
}
