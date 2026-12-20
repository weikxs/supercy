import XCTest

final class DevicesViewModelTests: XCTestCase {
    private var control: FakeSyncControl!
    private var scheduler: ManualScheduler!
    private var model: DevicesViewModel!

    override func setUp() {
        super.setUp()
        L10n.language = .english
        control = FakeSyncControl()
        control.overview = SyncDemo.overview(now: demoNow)
        scheduler = ManualScheduler()
        model = DevicesViewModel(control: control, scheduler: scheduler, clock: ManualClock(demoNow),
                                 suggestedName: "Demo Mac (2)")
    }

    func testThePageLoadsAndKeepsAskingOnlyWhileShown() {
        model.appeared()
        XCTAssertEqual(model.overview, SyncDemo.overview(now: demoNow))
        XCTAssertEqual(scheduler.activeRepeating.map(\.interval), [DevicesViewModel.refreshInterval])

        control.overview.connected = 2
        scheduler.fireRepeating()
        XCTAssertEqual(model.overview.connected, 2)

        model.disappeared()
        XCTAssertTrue(scheduler.activeRepeating.isEmpty)
    }

    func testAChangeReloadsTheShownPageOnceForABurst() throws {
        model.appeared()
        let loads = control.requests.count
        control.overview.connected = 2

        model.syncChanged()
        model.syncChanged()
        model.syncChanged()
        XCTAssertEqual(control.requests.count, loads, "nothing is asked before the burst is over")
        XCTAssertEqual(scheduler.once.count, 1)
        try XCTUnwrap(scheduler.pendingOnce).block()

        XCTAssertEqual(control.requests.count, loads + 1)
        XCTAssertEqual(control.requests.last, .overview)
        XCTAssertEqual(model.overview.connected, 2)
        XCTAssertEqual(scheduler.activeRepeating.map(\.interval), [DevicesViewModel.refreshInterval])
    }

    func testAChangeAsksNothingWhenNeitherThePageNorAPairingIsShown() {
        model.appeared()
        model.disappeared()
        let asked = control.requests.count

        model.syncChanged()

        XCTAssertTrue(scheduler.once.isEmpty)
        XCTAssertEqual(control.requests.count, asked)
    }

    func testAPairingChangeIsAskedForWithoutReloadingAHiddenPage() throws {
        model.addDevice()
        control.pairing.phase = .paired

        model.syncChanged()
        try XCTUnwrap(scheduler.pendingOnce).block()

        XCTAssertEqual(control.requests, [.openPairing(name: "Demo Mac (2)"), .pairingState])
        XCTAssertEqual(model.pairing.phase, .paired)
    }

    func testThisDevicesNameReplacesTheSuggestionButNotWhatIsBeingTyped() {
        control.overview = .empty
        model.refresh()
        XCTAssertEqual(model.deviceName, "Demo Mac (2)")

        control.overview = SyncDemo.overview(now: demoNow)
        model.refresh()
        XCTAssertEqual(model.deviceName, "Demo Mac")

        model.deviceName = "Demo Mac Studio"
        model.refresh(quietly: true)
        XCTAssertEqual(model.deviceName, "Demo Mac Studio")
        model.renameThisDevice()
        XCTAssertEqual(control.requests.last, .renameThisDevice(name: "Demo Mac Studio"))
    }

    func testRequestsNameTheDeviceOrItem() {
        let overview = SyncDemo.overview(now: demoNow)
        model.remove(overview.devices[1])
        model.resume(overview.devices[2])
        model.confirm(overview.devices[2])
        model.restore(overview.hidden[0])
        model.approveNetworks()
        model.forgetNetworks()
        model.forgetAllNetworks()
        model.leave()

        XCTAssertEqual(control.requests, [
            .removeDevice(id: SyncDemo.pcId), .resumeDevice(id: SyncDemo.laptopId), .confirmDevice(id: SyncDemo.laptopId),
            .restoreHidden(id: overview.hidden[0].id), .approveNetworks, .forgetNetworks, .forgetAllNetworks, .leave,
        ])
    }

    func testAddingADeviceShowsThePairingWindowAndFollowsIt() throws {
        model.addDevice()

        XCTAssertTrue(model.isPairingShown)
        XCTAssertEqual(control.requests, [.openPairing(name: "Demo Mac (2)")])
        XCTAssertEqual(model.pairing.phase, .waiting)
        XCTAssertTrue(scheduler.activeRepeating.isEmpty, "the pairing is not polled")

        control.pairing.phase = .confirm
        model.syncChanged()
        try XCTUnwrap(scheduler.pendingOnce).block()
        XCTAssertEqual(model.pairing.phase, .confirm)
        model.answer(matches: true)
        XCTAssertEqual(control.requests.last, .answerPairing(matches: true))

        model.closePairing()
        XCTAssertFalse(model.isPairingShown)
        XCTAssertTrue(control.requests.contains(.cancelPairing), "closing an unfinished pairing cancels it")
        XCTAssertTrue(scheduler.activeRepeating.isEmpty)
        XCTAssertEqual(model.pairing, .idle)
    }

    func testAPairingThatCannotStartShowsWhyAndNoWindow() {
        control.failure = SupercyError.NoNetwork(message: "No usable local network is up")

        model.addDevice()

        XCTAssertFalse(model.isPairingShown)
        XCTAssertEqual(model.error, "No usable local network is up")
    }

    func testJoiningSendsTheTrimmedCodeAndTheChosenWindow() {
        model.startJoining()
        XCTAssertTrue(model.isPairingShown)
        model.join(code: "   ")
        XCTAssertTrue(control.requests.isEmpty)

        model.join(code: " 12345678\n")
        XCTAssertEqual(control.requests.last, .joinPairing(name: "Demo Mac (2)", code: "12345678", window: nil))

        control.pairing.code = "12345678"
        control.pairing.phase = .choose
        model.pollPairing()
        model.choose(PairingState.Window(shortFingerprint: "91C4", remainingSeconds: 60))
        XCTAssertEqual(control.requests.last, .joinPairing(name: "Demo Mac (2)", code: "12345678", window: "91C4"))
    }

    func testAnEmptyOrLongNameIsRefusedBeforeAskingTheCore() {
        model.deviceName = "  "
        model.addDevice()
        model.deviceName = String(repeating: "x", count: 33)
        model.renameThisDevice()

        XCTAssertTrue(control.requests.isEmpty)
        XCTAssertEqual(model.error, L10n.text(.deviceNameInvalid))
    }
}
