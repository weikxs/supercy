import Foundation
import XCTest

/// Answers every request with a fixed reply and records what was asked.
private final class FakeFetcher: ReleaseFetching {
    let answer: (data: Data, status: Int)?
    private(set) var requests: [URLRequest] = []

    init(_ answer: (data: Data, status: Int)?) {
        self.answer = answer
    }

    func fetch(_ request: URLRequest, completion: @escaping ((data: Data, status: Int)?) -> Void) {
        requests.append(request)
        completion(answer)
    }
}

private func releaseJSON(_ tag: String, page: String = "https://github.com/weikxs/supercy/releases/tag/v9") -> Data {
    Data(#"{"tag_name": "\#(tag)", "html_url": "\#(page)", "name": "demo"}"#.utf8)
}

final class UpdateCheckerTests: XCTestCase {
    func testVersionsCompareByNumberAndPreReleasesComeFirst() {
        XCTAssertTrue(UpdateChecker.isNewer("0.3.0", than: "0.2.9"))
        XCTAssertTrue(UpdateChecker.isNewer("0.10.0", than: "0.9.0"))
        XCTAssertTrue(UpdateChecker.isNewer("1.0", than: "0.9.9"))
        XCTAssertFalse(UpdateChecker.isNewer("0.2.0", than: "0.2"))
        XCTAssertTrue(UpdateChecker.isNewer("1.0.0", than: "1.0.0-beta.2"))
        XCTAssertFalse(UpdateChecker.isNewer("1.0.0-beta.2", than: "1.0.0"))
        XCTAssertTrue(UpdateChecker.isNewer("1.0.0-beta.10", than: "1.0.0-beta.2"))
    }

    func testAnswersAreReadIntoResults() {
        XCTAssertEqual(UpdateChecker.result(data: releaseJSON("v0.3.0"), status: 200, current: "0.2.0"),
                       .available(ReleaseInfo(version: "0.3.0",
                                              page: URL(string: "https://github.com/weikxs/supercy/releases/tag/v9")!)))
        XCTAssertEqual(UpdateChecker.result(data: releaseJSON("v0.2.0"), status: 200, current: "0.2.0"),
                       .upToDate(current: "0.2.0"))
        XCTAssertEqual(UpdateChecker.result(data: Data(), status: 404, current: "0.2.0"), .noRelease)
        XCTAssertEqual(UpdateChecker.result(data: Data("{}".utf8), status: 200, current: "0.2.0"), .failed)
        XCTAssertEqual(UpdateChecker.result(data: releaseJSON("v1.0.0"), status: 500, current: "0.2.0"), .failed)
    }

    func testOnlyGitHubReleasePagesAreOpened() {
        XCTAssertEqual(UpdateChecker.result(data: releaseJSON("v9.0.0", page: "https://example.com/x"), status: 200,
                                            current: "0.2.0"), .failed)
        XCTAssertEqual(UpdateChecker.result(data: releaseJSON("v9.0.0", page: "http://github.com/x"), status: 200,
                                            current: "0.2.0"), .failed)
    }

    func testTheRequestCarriesNoCookiesAndNoUserData() {
        let request = UpdateChecker.request()
        XCTAssertEqual(request.url, UpdateChecker.latestReleaseURL)
        XCTAssertEqual(request.httpMethod, "GET")
        XCTAssertFalse(request.httpShouldHandleCookies)
        XCTAssertNil(request.httpBody)
        XCTAssertEqual(Set((request.allHTTPHeaderFields ?? [:]).keys), ["Accept", "User-Agent"])
        XCTAssertNil(request.url?.query)
    }

    func testCheckAsksOnceAndAnswersOnTheMainThread() {
        let fetcher = FakeFetcher(nil)
        let answered = expectation(description: "answered")
        UpdateChecker(fetcher: fetcher).check(currentVersion: "0.2.0") { result in
            XCTAssertTrue(Thread.isMainThread)
            XCTAssertEqual(result, .failed)
            answered.fulfill()
        }
        wait(for: [answered], timeout: 2)
        XCTAssertEqual(fetcher.requests.count, 1)
    }

    func testTheIsolatedModeNeverChecks() {
        XCTAssertFalse(LaunchMode.isolated.allowsUpdateCheck)
        XCTAssertTrue(LaunchMode.normal.allowsUpdateCheck)
        XCTAssertTrue(LaunchMode.trial.allowsUpdateCheck)
    }
}
