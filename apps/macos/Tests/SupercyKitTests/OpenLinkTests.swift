import AppKit
import XCTest

final class OpenLinkTests: XCTestCase {
    func testOnlyWebLinksAreOpened() {
        let web = HistoryViewModel.webLink(in: [.url(url: " https://example.com/a?b=1 ", title: nil)])
        XCTAssertEqual(web, URL(string: "https://example.com/a?b=1"))
        XCTAssertNotNil(HistoryViewModel.webLink(in: [.url(url: "HTTP://example.com", title: "x")]))
        for unsafe in ["file:///etc/hosts", "javascript:alert(1)", "demo-app://open", "https://", "mailto:a@example.com"] {
            XCTAssertNil(HistoryViewModel.webLink(in: [.url(url: unsafe, title: nil)]), unsafe)
        }
        XCTAssertNil(HistoryViewModel.webLink(in: [.plainText(text: "https://example.com")]))
    }

    func testOpenLinkClosesThePanelForLinksOnly() throws {
        let rig = try Rig(self)
        rig.controller.start()
        rig.copy("plain words")
        rig.scheduler.fireRepeating()
        let model = HistoryViewModel(controller: rig.controller)
        var opened: [URL] = []
        model.onOpenURL = { opened.append($0) }

        XCTAssertFalse(model.perform(.openLink, nowMs: demoNow))
        XCTAssertTrue(opened.isEmpty)
    }
}
