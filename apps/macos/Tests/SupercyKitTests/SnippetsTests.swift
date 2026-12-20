import AppKit
import XCTest

final class SnippetsTests: XCTestCase {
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

    func testGroupsAreListedAfterTheHistoryAndCycledWithBrackets() throws {
        let (_, model) = try model()
        try model.createGroup(named: "Work")
        guard case let .group(work) = model.source else { return XCTFail("the new group is shown") }
        try model.shelf.createGroup(named: "Home")
        XCTAssertEqual(model.shelf.sources.count, 3)

        model.perform(.nextSource, nowMs: demoNow)
        XCTAssertNotEqual(model.source, .group(work))
        model.perform(.nextSource, nowMs: demoNow)
        XCTAssertEqual(model.source, .history)
        model.perform(.previousSource, nowMs: demoNow)
        model.perform(.previousSource, nowMs: demoNow)
        XCTAssertEqual(model.source, .group(work))
    }

    func testSnippetsAreWrittenSearchedPastedAndDeleted() throws {
        let (rig, model) = try model()
        rig.paster.isTrusted = true
        try model.createGroup(named: "Replies")
        var edited: [Snippet?] = []
        model.onEditSnippet = { edited.append($0) }
        XCTAssertTrue(model.perform(.newSnippet, nowMs: demoNow))
        XCTAssertEqual(edited.count, 1)
        XCTAssertNil(edited[0])

        try model.saveSnippet(id: nil, title: "Thanks", text: "Thank you, will do.")
        try model.saveSnippet(id: nil, title: "", text: "会议改到明天")
        XCTAssertEqual(model.rowCount, 2)
        // Pinyin initials of 会议改 (fuzzy search also matches letters in order, so "hy" alone
        // would find "Thank you" as well).
        model.query = "hyg"
        XCTAssertEqual(model.snippetRows.map(\.text), ["会议改到明天"])
        model.query = ""

        XCTAssertTrue(model.perform(.edit, nowMs: demoNow))
        XCTAssertEqual(edited.last??.title, "Thanks")
        try model.saveSnippet(id: try XCTUnwrap(model.selectedSnippet).id, title: "Thanks", text: "Thanks!")
        XCTAssertEqual(model.snippetRows.first?.text, "Thanks!")

        XCTAssertTrue(model.perform(.choose(plainText: nil, copyOnly: false), nowMs: demoNow))
        XCTAssertEqual(rig.pasteboard.readItems().first?.first?.data, Data("Thanks!".utf8))
        XCTAssertEqual(rig.paster.pasteCount, 1)

        model.perform(.delete, nowMs: demoNow)
        XCTAssertEqual(model.rowCount, 1)
        XCTAssertFalse(model.perform(.togglePin, nowMs: demoNow), "history commands do nothing in a group")
    }

    func testNumbersChooseTheListedSnippets() throws {
        let (rig, model) = try model()
        try model.createGroup(named: "Replies")
        try model.saveSnippet(id: nil, title: "One", text: "first")
        try model.saveSnippet(id: nil, title: "Two", text: "second")
        let second = model.snippetRows[1].text

        XCTAssertTrue(model.perform(.selectNumber(2), nowMs: demoNow))
        XCTAssertEqual(model.selectedIndex, 1)
        XCTAssertEqual(rig.pasteboard.readItems().first?.first?.data, Data(second.utf8))
        XCTAssertFalse(model.perform(.selectNumber(3), nowMs: demoNow), "there is no third snippet")
        XCTAssertEqual(model.selectedIndex, 1)
    }

    func testAddToSnippetsOffersTheSelectedTextOrTheMergedRows() throws {

        let (_, model) = try model(copies: ["second", "first"])
        var offered: [String] = []
        XCTAssertFalse(model.perform(.addToSnippets, nowMs: demoNow), "nothing without a menu to offer")
        model.onAddToSnippets = { offered.append($0) }

        XCTAssertTrue(model.perform(.addToSnippets, nowMs: demoNow))
        model.perform(.extendDown, nowMs: demoNow)
        XCTAssertTrue(model.perform(.addToSnippets, nowMs: demoNow))
        XCTAssertEqual(offered, ["first", "first\nsecond"])
    }

    func testDeletingAGroupGoesBackToTheHistory() throws {
        let (_, model) = try model()
        try model.createGroup(named: "Temporary")
        try model.saveSnippet(id: nil, title: "", text: "x")
        try model.deleteShownGroup()
        XCTAssertEqual(model.source, .history)
        XCTAssertTrue(model.shelf.groups.isEmpty)
    }

    func testSnippetTitlesFallBackToTheFirstLine() {
        let titled = Snippet(id: "a", groupId: "g", title: "Address", text: "1 Demo Road")
        let untitled = Snippet(id: "b", groupId: "g", title: "", text: "\n  Line one  \nLine two")
        XCTAssertEqual(SnippetShelf.title(of: titled), "Address")
        XCTAssertEqual(SnippetShelf.title(of: untitled), "Line one")
    }
}
