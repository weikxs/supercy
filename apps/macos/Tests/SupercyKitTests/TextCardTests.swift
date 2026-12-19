import AppKit
import XCTest

final class TextCardTests: XCTestCase {
    func testCardsWrapToAReadableWidthAndFollowTheScale() throws {
        let short = try XCTUnwrap(TextCard.image(for: "Hello", scale: 2))
        XCTAssertLessThan(short.width, Int(TextCard.maxWidth * 2))
        XCTAssertGreaterThan(short.height, Int(TextCard.padding * 4))
        let long = try XCTUnwrap(TextCard.image(for: String(repeating: "word ", count: 2_000), scale: 1))
        XCTAssertLessThanOrEqual(long.width, Int(TextCard.maxWidth))
        XCTAssertLessThanOrEqual(long.height, Int(TextCard.maxHeight))
        XCTAssertNil(TextCard.image(for: " \n ", scale: 2))
    }

    func testPinToScreenShowsATextItemAsACard() throws {
        let rig = try Rig(self)
        rig.controller.start()
        rig.copy("Meeting at 10")
        rig.scheduler.fireRepeating()
        let model = HistoryViewModel(controller: rig.controller)
        var pinned: [String] = []
        XCTAssertFalse(model.perform(.pinToScreen, nowMs: demoNow), "nothing happens without pins")
        model.onPinText = { pinned.append($0) }

        XCTAssertTrue(model.perform(.pinToScreen, nowMs: demoNow))
        XCTAssertEqual(pinned, ["Meeting at 10"])
    }
}
