import AppKit
import XCTest

final class MergeItemsTests: XCTestCase {
    private func model(with texts: [String]) throws -> (Rig, HistoryViewModel) {
        let rig = try Rig(self)
        rig.controller.start()
        for (offset, text) in texts.enumerated() {
            rig.clock.now = demoNow + UInt64(offset)
            rig.copy(text)
            rig.scheduler.fireRepeating()
        }
        return (rig, HistoryViewModel(controller: rig.controller))
    }

    func testShiftArrowsSelectARangeAndPlainArrowsEndIt() throws {
        let (_, model) = try model(with: ["c", "b", "a"])
        XCTAssertEqual(model.selectedRows, 0...0)
        model.perform(.extendDown, nowMs: demoNow)
        model.perform(.extendDown, nowMs: demoNow)
        XCTAssertEqual(model.selectedRows, 0...2)
        model.perform(.extendUp, nowMs: demoNow)
        XCTAssertEqual(model.selectedRows, 0...1)
        model.perform(.moveDown, nowMs: demoNow)
        XCTAssertEqual(model.selectedRows, 2...2)
    }

    func testMergingJoinsTheSelectedTextsInListOrderAndPastes() throws {
        let (rig, model) = try model(with: ["third", "second", "first"])
        rig.paster.isTrusted = true
        XCTAssertNil(model.mergedSelection, "one row is nothing to merge")
        XCTAssertFalse(model.perform(.merge(copyOnly: false), nowMs: demoNow))
        model.perform(.extendDown, nowMs: demoNow)
        model.perform(.extendDown, nowMs: demoNow)

        XCTAssertEqual(model.mergedSelection, "first\nsecond\nthird")
        XCTAssertTrue(model.perform(.merge(copyOnly: true), nowMs: demoNow))
        XCTAssertEqual(rig.pasteboard.readItems().first?.first?.data, Data("first\nsecond\nthird".utf8))
        XCTAssertEqual(rig.paster.pasteCount, 0)
    }
}
