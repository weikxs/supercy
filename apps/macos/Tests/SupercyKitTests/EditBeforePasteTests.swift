import AppKit
import XCTest

final class EditBeforePasteTests: XCTestCase {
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

    func testEditHandsTheWholeTextOfATextItemToTheEditor() throws {
        let (_, model) = try model(with: ["Dear team,\nsee you at 10."])
        var edited: [String] = []
        XCTAssertFalse(model.perform(.edit, nowMs: demoNow), "nothing happens without an editor")
        model.onEditText = { _, text in edited.append(text) }

        XCTAssertTrue(model.perform(.edit, nowMs: demoNow))
        XCTAssertEqual(edited, ["Dear team,\nsee you at 10."])
    }

    func testTheEditedTextIsPastedAndTheItemStaysAsItWas() throws {
        let (rig, model) = try model(with: ["draft"])
        rig.paster.isTrusted = true
        var closed = 0
        model.onClose = { closed += 1 }

        XCTAssertEqual(model.useEditedText("final", keepAsNewItem: false, copyOnly: false), .pasted)

        XCTAssertEqual(closed, 1)
        XCTAssertEqual(rig.paster.pasteCount, 1)
        XCTAssertEqual(rig.pasteboard.readItems().first?.first?.data, Data("final".utf8))
        rig.scheduler.fireRepeating()
        XCTAssertEqual(rig.previews, ["draft"], "the edit is not recorded unless asked")
    }

    func testTheEditedTextCanBeKeptAsANewItemOrOnlyCopied() throws {
        let (rig, model) = try model(with: ["draft"])

        XCTAssertEqual(model.useEditedText("final", keepAsNewItem: true, copyOnly: true), .copied)

        XCTAssertEqual(rig.paster.pasteCount, 0)
        XCTAssertEqual(Set(rig.previews), ["draft", "final"])
    }

    func testPastingWithoutTheAccessibilityPermissionAsksForIt() throws {
        let (rig, model) = try model(with: ["draft"])
        rig.paster.isTrusted = false
        var asked = 0
        model.onNeedsAccessibility = { asked += 1 }

        XCTAssertEqual(model.useEditedText("final", keepAsNewItem: false, copyOnly: false), .needsAccessibility)
        XCTAssertEqual(asked, 1)
    }
}
