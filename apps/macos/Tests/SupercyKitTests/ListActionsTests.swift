import AppKit
import XCTest

/// Edge cases of the list actions: empty lists, ranges, pins out of view, snippet targets.
final class ListActionsTests: XCTestCase {
    private func model(copies texts: [String] = []) throws -> (Rig, HistoryViewModel) {
        let rig = try Rig(self)
        rig.controller.start()
        for (offset, text) in texts.enumerated() {
            rig.clock.now = demoNow + UInt64(offset)
            rig.copy(text)
            rig.scheduler.fireRepeating()
        }
        return (rig, HistoryViewModel(controller: rig.controller))
    }

    func testMergingAndAddingAnEmptyListDoNothing() throws {
        let (_, model) = try model()
        model.onAddToSnippets = { _ in XCTFail("nothing to add") }
        XCTAssertNil(model.mergedSelection)
        XCTAssertFalse(model.perform(.merge(copyOnly: true), nowMs: demoNow))
        XCTAssertFalse(model.perform(.addToSnippets, nowMs: demoNow))
        model.query = "no such text"
        XCTAssertNil(model.mergedSelection)
    }

    func testDeletingARangeDeletesEveryRowInIt() throws {
        let (_, model) = try model(copies: ["d", "c", "b", "a"])
        model.perform(.extendDown, nowMs: demoNow)
        model.perform(.extendDown, nowMs: demoNow)
        model.perform(.delete, nowMs: demoNow)
        XCTAssertEqual(model.items.map(\.preview), ["d"])
        XCTAssertEqual(model.selectedIndex, 0)
        XCTAssertNil(model.selectionAnchor)
    }

    func testPinningKeepsTheSameItemSelected() throws {
        let (_, model) = try model(copies: ["c", "b", "a"])
        model.moveSelection(by: 2)
        let chosen = try XCTUnwrap(model.selected)
        model.perform(.togglePin, nowMs: demoNow + 10)
        XCTAssertEqual(model.selected?.id, chosen.id, "the selection follows the item into the pinned rows")
    }

    func testAPinKeyFindsAPinOutsideTheSearchResults() throws {
        let (rig, model) = try model(copies: ["pinned note", "other"])
        rig.paster.isTrusted = true
        model.moveSelection(by: 1)
        model.perform(.togglePin, nowMs: demoNow + 10)
        let pinned = try XCTUnwrap(model.items.first { $0.pinned })
        model.query = "other"
        XCTAssertFalse(model.items.contains { $0.id == pinned.id })
        XCTAssertTrue(model.perform(.pinKey("a"), nowMs: demoNow + 20))
        XCTAssertEqual(rig.pasteboard.readItems().first?.first?.data, Data("pinned note".utf8))
    }

    func testANewSnippetGoesToTheGroupListedWhenEditingBegan() throws {
        let (_, model) = try model()
        try model.createGroup(named: "First")
        let first = try XCTUnwrap(model.shownGroup)
        try model.createGroup(named: "Second")
        try model.saveSnippet(id: nil, title: "", text: "kept", in: first)
        XCTAssertEqual(model.shelf.snippets(in: first, query: "", mode: .fuzzy).map(\.text), ["kept"])
        XCTAssertTrue(model.snippetRows.isEmpty, "the listed group is unchanged")

        model.show(.history)
        XCTAssertThrowsError(try model.saveSnippet(id: nil, title: "", text: "lost"), "no group, no silent drop")
    }

    func testSnippetTitlesSplitWindowsLineBreaks() {
        let snippet = Snippet(id: "a", groupId: "g", title: "", text: "first line\r\nsecond line")
        XCTAssertEqual(SnippetShelf.title(of: snippet), "first line")
    }

    func testImagesAreConvertedToPNGForTheEditor() throws {
        let context = try XCTUnwrap(CGContext(data: nil, width: 4, height: 3, bitsPerComponent: 8, bytesPerRow: 0,
                                              space: CGColorSpaceCreateDeviceRGB(),
                                              bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        let image = try XCTUnwrap(context.makeImage())
        let png = try XCTUnwrap(CaptureImage.png(image))
        XCTAssertEqual(CaptureImage.asPNG(png), png, "PNG is used as it is")
        let jpeg = try XCTUnwrap(NSBitmapImageRep(cgImage: image).representation(using: .jpeg, properties: [:]))
        let converted = try XCTUnwrap(CaptureImage.asPNG(jpeg))
        XCTAssertTrue(converted.starts(with: [0x89, 0x50, 0x4E, 0x47]))
        XCTAssertEqual(CaptureImage.decode(converted)?.width, 4)
        XCTAssertNil(CaptureImage.asPNG(Data("not an image".utf8)))
    }

    func testKindNamesAreLocalized() {
        XCTAssertEqual(RowPresentation.kindName(.url), L10n.text(.kindLink))
    }
}
