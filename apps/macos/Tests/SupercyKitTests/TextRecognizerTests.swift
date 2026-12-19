import AppKit
import CoreText
import XCTest

/// A white image with `text` drawn in black, large and plain. Never a real screenshot.
private func imageWithText(_ text: String, width: Int = 900, height: Int = 140) throws -> CGImage {
    let space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB))
    let context = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
                                          bytesPerRow: 0, space: space,
                                          bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
    context.setFillColor(CGColor(red: 1, green: 1, blue: 1, alpha: 1))
    context.fill(CGRect(x: 0, y: 0, width: width, height: height))
    let font = CTFontCreateWithName("Helvetica" as CFString, 56, nil)
    let attributes: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: CGColor(gray: 0, alpha: 1)]
    let line = CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: attributes))
    context.textPosition = CGPoint(x: 30, y: 45)
    CTLineDraw(line, context)
    return try XCTUnwrap(context.makeImage())
}

final class TextRecognizerTests: XCTestCase {
    func testLinesAreTrimmedAndEmptyOnesLeftOut() {
        XCTAssertEqual(TextRecognizer.joined(["  Hello ", "", "  ", "Supercy"]), "Hello\nSupercy")
        XCTAssertEqual(TextRecognizer.joined([]), "")
    }

    func testReadsTheTextDrawnInAnImage() throws {
        let text = try XCTUnwrap(TextRecognizer.text(in: try imageWithText("Hello from Supercy")))

        XCTAssertTrue(text.lowercased().contains("hello"), "recognized: \(text)")
    }

    func testAnImageWithoutTextGivesEmptyText() throws {
        let blank = try XCTUnwrap(makeTestImage(width: 200, height: 120) { _, _ in (255, 255, 255) })

        XCTAssertEqual(TextRecognizer.text(in: blank), "")
    }

    func testEncodedImagesAreDecodedFirstAndOtherDataIsRefused() throws {
        let png = try XCTUnwrap(CaptureImage.png(try imageWithText("Hello again")))

        XCTAssertTrue(try XCTUnwrap(TextRecognizer.text(inImageData: png)).lowercased().contains("hello"))
        XCTAssertNil(TextRecognizer.text(inImageData: Data("not an image".utf8)))
    }
}

final class HistoryCopyTextTests: XCTestCase {
    func testCopyTextHandsOverTheSelectedImageAndClosesThePanel() throws {
        let rig = try Rig(self)
        rig.controller.start()
        let png = try XCTUnwrap(CaptureImage.png(try XCTUnwrap(makeTestImage(width: 4, height: 4) { _, _ in (9, 9, 9) })))
        rig.pasteboard.write(items: [[PasteboardEntry(type: PasteboardType.png, data: png)]])
        rig.scheduler.fireRepeating()
        let model = HistoryViewModel(controller: rig.controller)
        var handed: [Data] = []
        var closed = 0
        model.onClose = { closed += 1 }

        XCTAssertFalse(model.perform(.copyText, nowMs: demoNow), "without recognition nothing happens")
        model.onCopyText = { handed.append($0) }
        XCTAssertTrue(model.perform(.copyText, nowMs: demoNow))

        XCTAssertEqual(handed.count, 1)
        XCTAssertFalse(handed[0].isEmpty)
        XCTAssertEqual(closed, 1)
    }

    func testCopyTextIgnoresTextItems() throws {
        let rig = try Rig(self)
        rig.controller.start()
        rig.copy("plain text")
        rig.scheduler.fireRepeating()
        let model = HistoryViewModel(controller: rig.controller)
        model.onCopyText = { _ in XCTFail("text items have no image") }

        XCTAssertFalse(model.perform(.copyText, nowMs: demoNow))
    }
}
