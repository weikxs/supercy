import XCTest

final class SyncEventsTests: XCTestCase {
    override func setUp() {
        super.setUp()
        L10n.language = .english
    }

    func testCallbacksFromOtherThreadsArriveOnTheMainQueueAsEvents() {
        var events: [SyncEvent] = []
        let arrived = expectation(description: "every event on the main queue")
        arrived.expectedFulfillmentCount = 4
        let observer = MainQueueSyncObserver { event in
            XCTAssertTrue(Thread.isMainThread)
            events.append(event)
            arrived.fulfill()
        }
        let device = SyncDemo.syncDevice(SyncDemo.pc(now: demoNow))

        DispatchQueue.global().sync {
            observer.itemsReceived(added: ["a1", "a2"], changed: ["c1"], writeToClipboard: true)
            observer.memberJoined(device: device)
            observer.thisDeviceRemoved(removedBy: ["Demo PC"])
            observer.syncStateChanged(status: SyncStatus(state: .paused, connected: 0))
        }
        wait(for: [arrived], timeout: 5)

        XCTAssertEqual(events, [
            .itemsReceived(added: ["a1", "a2"], changed: ["c1"], writeToClipboard: true),
            .memberJoined(DeviceInfo(device)),
            .thisDeviceRemoved(by: ["Demo PC"]),
            .stateChanged(.paused, connected: 0),
        ])
    }

    func testNewAndPausedDevicesAreAnnouncedWithTheirFingerprint() {
        let pc = SyncDemo.pc(now: demoNow)

        XCTAssertEqual(SyncNotice.notice(for: .memberJoined(pc)),
                       SyncNotice(title: "New device joined", body: "Demo PC · 91C4", opensDevices: true))
        XCTAssertEqual(SyncNotice.notice(for: .peerPaused(pc, .manyDeletes))?.title, "Sync paused with Demo PC · 91C4")
        XCTAssertNil(SyncNotice.notice(for: .devicesChanged))
        XCTAssertNil(SyncNotice.notice(for: .itemsReceived(added: ["a1"], changed: [], writeToClipboard: false)))
        XCTAssertTrue(SyncNotice.removedDetail(by: ["Demo PC", "Demo Laptop"]).hasPrefix("Removed by Demo PC, Demo Laptop."))
        XCTAssertTrue(SyncNotice.removedDetail(by: []).hasPrefix("Removed by another device."))
    }

    func testOnlyTheNewestAddedItemIsWrittenAndOnlyWhenAsked() {
        XCTAssertEqual(ReceivedItems.toWrite(added: ["a1", "a2"], writeToClipboard: true), "a2")
        XCTAssertNil(ReceivedItems.toWrite(added: ["a1", "a2"], writeToClipboard: false))
        XCTAssertNil(ReceivedItems.toWrite(added: [], writeToClipboard: true))
    }

    func testAReceivedItemGoesOnThisMacsClipboardMarkedAndIsNotRecordedAgain() throws {
        let rig = try Rig(self)
        rig.controller.start()
        rig.copy("Sent from Demo PC")
        rig.scheduler.fireRepeating()
        let id = try XCTUnwrap(rig.engine.list(kind: nil, offset: 0, limit: 1).first?.id)
        let count = try rig.engine.itemCount()

        rig.controller.writeReceived(id: id)
        rig.scheduler.fireRepeating()

        let item = try XCTUnwrap(rig.pasteboard.readItems().first)
        XCTAssertTrue(rig.pasteboard.isLocalOnly, "never handed to Universal Clipboard")
        XCTAssertEqual(item.first { $0.type == PasteboardType.plainText }?.data, Data("Sent from Demo PC".utf8))
        XCTAssertTrue(item.contains { $0.type == PasteboardType.transient })
        XCTAssertTrue(item.contains { $0.type == PasteboardType.concealed })
        XCTAssertEqual(try rig.engine.itemCount(), count)
        XCTAssertEqual(rig.previews, ["Sent from Demo PC"])
    }
}
