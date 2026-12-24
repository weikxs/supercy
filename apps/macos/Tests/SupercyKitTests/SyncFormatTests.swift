import XCTest

final class SyncFormatTests: XCTestCase {
    override func setUp() {
        super.setUp()
        L10n.language = .english
    }

    override func tearDown() {
        L10n.language = .english
        super.tearDown()
    }

    func testTheCountdownShowsMinutesAndSecondsRoundedUpAndNeverNegative() {
        XCTAssertEqual(SyncFormat.countdown(untilMs: demoNow + 120_000, nowMs: demoNow), "2:00")
        XCTAssertEqual(SyncFormat.countdown(untilMs: demoNow + 59_001, nowMs: demoNow), "1:00")
        XCTAssertEqual(SyncFormat.countdown(untilMs: demoNow + 9_000, nowMs: demoNow), "0:09")
        XCTAssertEqual(SyncFormat.countdown(untilMs: demoNow, nowMs: demoNow + 5_000), "0:00")
    }

    func testTimesAgoUseTheLargestWholeUnit() {
        XCTAssertEqual(SyncFormat.ago(demoNow - 30_000, nowMs: demoNow), "just now")
        XCTAssertEqual(SyncFormat.ago(demoNow - 5 * 60_000, nowMs: demoNow), "5 min ago")
        XCTAssertEqual(SyncFormat.ago(demoNow - 3 * 3_600_000, nowMs: demoNow), "3 h ago")
        XCTAssertEqual(SyncFormat.ago(demoNow - 2 * SyncDemo.day, nowMs: demoNow), "2 d ago")
        XCTAssertEqual(SyncFormat.ago(demoNow - 5 * 60_000, nowMs: demoNow).isEmpty, false)
        L10n.language = .chinese
        XCTAssertEqual(SyncFormat.ago(demoNow - 5 * 60_000, nowMs: demoNow), "5 分钟前")
    }

    func testADeviceIsShownWithItsShortFingerprint() {
        XCTAssertEqual(SyncFormat.title(of: SyncDemo.pc(now: demoNow)), "Demo PC · 91C4")
        XCTAssertEqual(SyncFormat.title(name: nil, shortFingerprint: "07B9"), "Unnamed device · 07B9")
        XCTAssertEqual(SyncFormat.title(name: "", shortFingerprint: "07B9"), "Unnamed device · 07B9")
    }

    func testPresenceAndOrigin() {
        let devices = SyncDemo.overview(now: demoNow).devices
        XCTAssertEqual(SyncFormat.presence(of: devices[0], nowMs: demoNow), "This device")
        XCTAssertEqual(SyncFormat.presence(of: devices[1], nowMs: demoNow), "Online")
        XCTAssertEqual(SyncFormat.presence(of: devices[2], nowMs: demoNow), "Last seen 5 min ago")
        var unseen = devices[2]
        unseen.lastSeenMs = nil
        XCTAssertEqual(SyncFormat.presence(of: unseen, nowMs: demoNow), "Not seen since Supercy started")
        XCTAssertTrue(SyncFormat.origin(of: devices[0], in: devices).hasPrefix("Started the group · joined "))
        XCTAssertTrue(SyncFormat.origin(of: devices[2], in: devices).hasPrefix("Added by Demo PC · 91C4 · joined "))
    }

    func testPairingCodesAreGroupedAndNamesSuggestedSafely() {
        XCTAssertEqual(SyncFormat.code("12345678"), "1234 5678")
        XCTAssertEqual(SyncFormat.code("123"), "123")
        XCTAssertEqual(SyncFormat.suggestedName("  Demo Mac\n "), "Demo Mac")
        XCTAssertEqual(SyncFormat.suggestedName(String(repeating: "x", count: 40)).count, SyncFormat.maxNameLength)
        XCTAssertEqual(SyncFormat.suggestedName(nil), "")
    }

    func testTheMenuNamesTheStateOnlyOncePaired() {
        XCTAssertNil(SyncFormat.menuTitle(.notSetUp))
        XCTAssertEqual(SyncFormat.menuTitle(.running), "Sync: On")
        XCTAssertEqual(SyncFormat.menuTitle(.noApprovedNetwork), "Sync: On")
        XCTAssertEqual(SyncFormat.menuTitle(.paused), "Sync: Paused")
        XCTAssertEqual(SyncFormat.menuTitle(.off), "Sync: Off")
        XCTAssertEqual(SyncFormat.state(.running, connected: 2), "Sync is on · 2 connected")
    }

    func testAKeyProblemAsksToPairAgainInBothLanguages() {
        XCTAssertTrue(SyncFormat.keyProblem(.exhausted).contains("Pair the devices again"))
        XCTAssertTrue(SyncFormat.keyProblem(.failed).contains("pair the devices again"))
        L10n.language = .chinese
        XCTAssertTrue(SyncFormat.keyProblem(.exhausted).contains("重新配对"))
        XCTAssertTrue(SyncFormat.keyProblem(.failed).contains("重新配对"))
    }

    func testANetworkWithoutAGatewayAddressCannotBeIdentified() {
        let unknown = NetworkInfo(interface: "en0", name: nil, canApprove: false, approved: false)
        XCTAssertEqual(SyncFormat.network(unknown), "This network can't be identified (en0), so sync can't be used on it")
        let approved = NetworkInfo(interface: "en0", name: nil, canApprove: true, approved: true)
        XCTAssertEqual(SyncFormat.network(approved), "Syncing on this network (en0)")
    }

    func testEveryCloseReasonAndHiddenItemHasText() {
        let reasons: [PairingCloseName] = [.expired, .tooManyWrongCodes, .wrongCode, .fingerprintMismatch,
                                           .confirmTimeout, .timeout, .busy, .unreachable, .severalWindows,
                                           .deviceRemoved, .alreadyMember, .groupFull, .versionMismatch,
                                           .wrongDevice, .cancelled, .failed]
        for language in [UILanguage.english, .chinese] {
            L10n.language = language
            XCTAssertEqual(Set(reasons.map(SyncFormat.closeReason)).count, reasons.count, "\(language)")
        }
        L10n.language = .english
        let hidden = SyncDemo.overview(now: demoNow).hidden[0]
        XCTAssertTrue(SyncFormat.hidden(hidden).hasPrefix("Deleted on Demo PC · restorable until "))
    }

    func testSettingsOpenAtTheNamedTab() {
        XCTAssertEqual(SettingsTab.from(arguments: ["Supercy", "--settings-ui", "--settings-tab", "devices"]), .devices)
        XCTAssertEqual(SettingsTab.from(arguments: ["Supercy", "--settings-tab"]), .general)
        XCTAssertEqual(SettingsTab.from(arguments: ["Supercy", "--settings-tab", "nonsense"]), .general)
    }

    func testTheQRCodeIsLargeEnoughToScan() throws {
        let image = try XCTUnwrap(QRCode.image(for: SyncDemo.invite.qrText))
        XCTAssertGreaterThanOrEqual(image.width, 200)
        XCTAssertEqual(image.width, image.height)
    }
}
