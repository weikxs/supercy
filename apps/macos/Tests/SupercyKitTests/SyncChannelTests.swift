import XCTest

final class SyncChannelTests: XCTestCase {
    /// The settings process's sync wired to `main` through the channel, as the two processes are.
    private func remote(_ main: SyncControl?, store: SettingsStore) -> RemoteSyncControl {
        var pending: String?
        return RemoteSyncControl(
            send: { line in pending = SettingsChannel.handle(line, store: store, sync: main, saved: { _ in }) },
            receive: { pending }
        )
    }

    func testEveryRequestSurvivesTheJSONForm() throws {
        let requests: [SyncRequest] = [
            .overview, .approveNetworks, .forgetNetworks, .forgetAllNetworks, .confirmDevice(id: SyncDemo.pcId),
            .resumeDevice(id: SyncDemo.pcId), .removeDevice(id: SyncDemo.pcId), .renameThisDevice(name: "Demo Mac"),
            .restoreHidden(id: String(repeating: "d", count: 32)), .leave, .openPairing(name: "Demo Mac"),
            .joinPairing(name: "Demo Mac", code: "12345678", window: nil),
            .joinPairing(name: "Demo Mac", code: "12345678", window: "R2XD"), .answerPairing(matches: false),
            .cancelPairing, .pairingState,
        ]
        let fake = FakeSyncControl()
        let channel = remote(fake, store: EngineSettingsStore(engine: try makeEngine(self)))

        for request in requests { _ = try channel.perform(request) }

        XCTAssertEqual(fake.requests, requests)
    }

    func testTheOverviewComesBackWhole() throws {
        let fake = FakeSyncControl()
        fake.overview = SyncDemo.overview(now: demoNow)
        let channel = remote(fake, store: EngineSettingsStore(engine: try makeEngine(self)))

        XCTAssertEqual(try channel.perform(.overview).overview, SyncDemo.overview(now: demoNow))
        XCTAssertEqual(try channel.perform(.openPairing(name: "Demo Mac")).pairing?.role, .opening)
    }

    func testAnUnpairedEngineShowsNothingToSyncAndExplainsRefusals() throws {
        let engine = try makeEngine(self)
        let channel = remote(EngineSyncControl(engine: engine, clock: ManualClock(demoNow)),
                             store: EngineSettingsStore(engine: engine))

        let overview = try XCTUnwrap(try channel.perform(.overview).overview)
        XCTAssertEqual(overview.state, .notSetUp)
        XCTAssertTrue(overview.devices.isEmpty)
        XCTAssertTrue(overview.hidden.isEmpty)
        XCTAssertFalse(overview.isSetUp)
        XCTAssertEqual(try channel.perform(.pairingState).pairing, .idle)

        XCTAssertThrowsError(try channel.perform(.approveNetworks)) { error in
            XCTAssertFalse(SettingsModel.message(error).isEmpty)
        }
        XCTAssertThrowsError(try channel.perform(.answerPairing(matches: true)), "no check code is waiting")
    }

    func testTheMainProcessRefusesSyncWithoutIt() throws {
        let channel = remote(nil, store: EngineSettingsStore(engine: try makeEngine(self)))

        XCTAssertThrowsError(try channel.perform(.overview)) { error in
            XCTAssertEqual(error as? SettingsChannelError, SettingsChannelError(message: "unreadable settings message"))
        }
    }

    func testTheOpenMessageSaysWhetherSyncIsThere() throws {
        let settings = try makeEngine(self).settings()

        XCTAssertEqual(SettingsChannel.parseOpen(SettingsChannel.openMessage(settings, language: .english, sync: true))?.sync, true)
        XCTAssertEqual(SettingsChannel.parseOpen(SettingsChannel.openMessage(settings, language: .english))?.sync, false)
    }

    func testTheSyncChangedNoticeIsNeverTakenForAnAnswer() throws {
        let notice = SettingsChannel.syncChangedMessage

        XCTAssertTrue(SettingsChannel.isSyncChanged(notice))
        XCTAssertFalse(SettingsChannel.isSyncChanged(#"{"type":"synced","reply":{}}"#))
        XCTAssertFalse(SettingsChannel.isSyncChanged("not json"))
        XCTAssertThrowsError(try SettingsChannel.reply(notice, type: "synced"))
    }

    func testThePairingsChangesAreAnnounced() throws {
        let control = EngineSyncControl(engine: try makeEngine(self), clock: ManualClock(demoNow))
        var changes = 0
        control.onChange = { changes += 1 }

        _ = control.pairing.begin(.joining, code: "12345678")
        control.pairing.reset()
        control.changed()

        XCTAssertEqual(changes, 3)
    }

    func testTheEngineReportsTheNetworkItWasGiven() throws {
        let engine = try makeEngine(self)
        let observation = NetworkObservation(interface: "en0", ssid: nil, gatewayMac: Data([0x02, 0, 0, 0, 0, 0x01]))

        let statuses = try engine.setNetworks(observations: [observation])
        let overview = try EngineSyncControl(engine: engine, clock: ManualClock(demoNow)).overview()

        XCTAssertEqual(statuses.map(\.interface), ["en0"])
        XCTAssertEqual(overview.networks, [NetworkInfo(interface: "en0", name: nil, canApprove: true, approved: false)])
    }

    func testAFreshEngineHasNoKeyProblem() throws {
        let overview = try EngineSyncControl(engine: try makeEngine(self), clock: ManualClock(demoNow)).overview()

        XCTAssertNil(overview.keyProblem)
    }

    func testTheKeyProblemCrossesThePipe() throws {
        let fake = FakeSyncControl()
        var overview = SyncDemo.overview(now: demoNow)
        overview.keyProblem = .exhausted
        fake.overview = overview
        let channel = RemoteSyncControl(send: { _ in }, receive: { nil })
        let reply = SettingsChannel.handle(try SettingsChannel.syncMessage(.overview),
                                           store: EngineSettingsStore(engine: try makeEngine(self)), sync: fake,
                                           saved: { _ in })
        let piped = RemoteSyncControl(send: { _ in }, receive: { reply })

        XCTAssertEqual(try piped.perform(.overview).overview?.keyProblem, .exhausted)
        XCTAssertThrowsError(try channel.perform(.overview), "no answer is an error, not an empty page")
    }

    func testAnOverviewWithoutAKeyProblemFieldStillReads() throws {
        let data = Data(#"{"state":"running","connected":0,"devices":[],"networks":[],"hidden":[]}"#.utf8)

        let overview = try JSONDecoder().decode(SyncOverview.self, from: data)

        XCTAssertNil(overview.keyProblem)
        XCTAssertEqual(KeyProblemName(SyncKeyProblem.failed), .failed)
        XCTAssertEqual(KeyProblemName(SyncKeyProblem.exhausted), .exhausted)
    }
}
