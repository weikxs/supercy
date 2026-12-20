import XCTest

final class PairingFlowTests: XCTestCase {
    private let peerDevice = SyncDemo.syncDevice(SyncDemo.pc(now: demoNow))

    func testTheOpeningSideGoesFromTheCodeToTheCheckCodeToPaired() {
        let flow = PairingFlow()
        var changes: [PairingState.Phase] = []
        flow.onChange = { changes.append($0.phase) }

        _ = flow.begin(.opening)
        flow.opened(SyncDemo.invite)
        XCTAssertEqual(flow.state.invite?.code, "12345678")
        XCTAssertEqual(flow.state.invite?.expiresAtMs, demoNow + 119_000)

        let current = flow.generationForTests
        flow.receive(.peerConnected, generation: current)
        flow.receive(.wrongCode, generation: current)
        flow.receive(.wrongCode, generation: current)
        XCTAssertTrue(flow.state.peerConnected)
        XCTAssertEqual(flow.state.wrongCodes, 2)

        flow.receive(.confirmFingerprint(peerName: "Demo PC", peerPlatform: .windows, fingerprint: "3F2A 91C4",
                                         checkCode: "123456"), generation: current)
        XCTAssertEqual(flow.state.peer, PairingState.Peer(name: "Demo PC", platform: .windows, fingerprint: "3F2A 91C4",
                                                          checkCode: "123456"))
        flow.answered(matches: true)
        flow.receive(.paired(device: peerDevice), generation: current)
        flow.receive(.closed(reason: .cancelled), generation: current)

        XCTAssertEqual(flow.state.phase, .paired, "a finished pairing stays finished")
        XCTAssertEqual(flow.state.paired?.name, "Demo PC")
        XCTAssertFalse(flow.state.isActive)
        XCTAssertEqual(changes, [.waiting, .waiting, .waiting, .waiting, .waiting, .confirm, .answered, .paired])
    }

    func testSeveralWindowsKeepTheListToChooseFrom() {
        let flow = PairingFlow()
        _ = flow.begin(.joining, code: "12345678")
        let current = flow.generationForTests
        let windows = [PairingWindowInfo(shortFingerprint: "3F2A", remainingSeconds: 90),
                       PairingWindowInfo(shortFingerprint: "91C4", remainingSeconds: 80)]

        flow.receive(.chooseWindow(windows: windows), generation: current)
        flow.receive(.closed(reason: .severalWindows), generation: current)

        XCTAssertEqual(flow.state.phase, .choose)
        XCTAssertEqual(flow.state.windows.map(\.shortFingerprint), ["3F2A", "91C4"])
        XCTAssertEqual(flow.state.code, "12345678")
        XCTAssertTrue(flow.state.isActive)
    }

    func testAClosedPairingSaysWhyAndADifferentCheckCodeEndsIt() {
        let flow = PairingFlow()
        _ = flow.begin(.joining, code: "87654321")
        flow.receive(.closed(reason: .wrongCode), generation: flow.generationForTests)
        XCTAssertEqual(flow.state.phase, .closed)
        XCTAssertEqual(flow.state.closeReason, .wrongCode)

        _ = flow.begin(.opening)
        flow.receive(.confirmFingerprint(peerName: "Demo PC", peerPlatform: .windows, fingerprint: "3F2A",
                                         checkCode: "654321"), generation: flow.generationForTests)
        flow.answered(matches: false)
        XCTAssertEqual(flow.state.closeReason, .fingerprintMismatch)
    }

    func testEventsOfAnEarlierOrCancelledPairingAreDropped() {
        let flow = PairingFlow()
        _ = flow.begin(.opening)
        let first = flow.generationForTests
        _ = flow.begin(.opening)

        flow.receive(.peerConnected, generation: first)
        XCTAssertFalse(flow.state.peerConnected)

        let second = flow.generationForTests
        flow.cancelled()
        flow.receive(.paired(device: peerDevice), generation: second)
        XCTAssertEqual(flow.state.phase, .closed)
        XCTAssertEqual(flow.state.closeReason, .cancelled)
    }

    func testTheObserverDeliversOnTheMainQueue() {
        let flow = PairingFlow()
        let observer = flow.begin(.opening)
        let delivered = expectation(description: "event on the main queue")
        flow.onChange = { state in
            XCTAssertTrue(Thread.isMainThread)
            XCTAssertTrue(state.peerConnected)
            delivered.fulfill()
        }

        DispatchQueue.global().async { observer.pairingEvent(event: .peerConnected) }

        wait(for: [delivered], timeout: 5)
    }

    func testPairingStatesCrossThePipe() throws {
        var state = PairingState(role: .opening, phase: .waiting)
        state.invite = PairingState.Invite(qrText: SyncDemo.invite.qrText, code: "12345678", shortFingerprint: "3F2A",
                                           expiresAtMs: demoNow)
        state.wrongCodes = 1
        let data = try JSONEncoder().encode(state)
        XCTAssertEqual(try JSONDecoder().decode(PairingState.self, from: data), state)
    }
}

extension PairingFlow {
    /// The current pairing's number, to feed events as its observer would.
    var generationForTests: Int { currentGeneration }
}
