import XCTest

final class SettingsChannelTests: XCTestCase {
    private func changed(_ base: Settings) -> Settings {
        var s = base
        s.maxItems = 200; s.maxImageTotalBytes = 2 * 1024 * 1024; s.detectSensitive = false
        s.ignoredApps = ["com.example.notes"]; s.allowListMode = true; s.allowedApps = ["com.example.editor"]
        s.ignoredTypes = ["com.example.private-type"]; s.ignorePatterns = ["^otp"]; s.recordImages = false
        s.searchMode = .mixed; s.sort = .copyCount; s.pinPosition = .bottom; s.pasteAutomatically = false
        s.popupPosition = .screenCenter; s.historyShortcut = "ctrl+opt+v"; s.pollIntervalMs = 700
        s.showSpecialChars = true; s.menuIcon = .scissors; s.showRecentInMenuBar = true; s.clearOnQuit = true
        s.visibleItems = 30; s.imagePreviewHeight = 64; s.language = .simplifiedChinese
        s.titleLength = 60; s.captureDefault = .annotate; s.restorePins = true; s.hideDesktopIcons = true
        s.syncEnabled = true; s.syncPaused = true; s.syncWriteToClipboard = true; s.syncClear = false
        return s
    }

    func testEveryFieldSurvivesTheJSONForm() throws {
        let settings = changed(try makeEngine(self).settings())

        XCTAssertEqual(SettingsCoding.decode(SettingsCoding.encode(settings)), settings)
    }

    func testAMissingOrMistypedFieldIsRefused() throws {
        var object = SettingsCoding.encode(try makeEngine(self).settings())
        object["sort"] = "sideways"
        XCTAssertNil(SettingsCoding.decode(object))
        object.removeValue(forKey: "sort")
        XCTAssertNil(SettingsCoding.decode(object))
    }

    func testTheSettingsProcessSavesThroughTheMainProcess() throws {
        let engine = try makeEngine(self)
        let host = EngineSettingsStore(engine: engine)
        var savedInMain: [Settings] = []
        var pending: String?
        let open = try XCTUnwrap(SettingsChannel.parseOpen(SettingsChannel.openMessage(try engine.settings(), language: .chinese)))
        let remote = RemoteSettingsStore(
            initial: open.settings,
            send: { line in pending = SettingsChannel.handle(line, store: host, saved: { savedInMain.append($0) }) },
            receive: { pending }
        )
        let model = try SettingsModel(store: remote, system: FakeSystem())

        model.update { $0.maxItems = 300 }
        model.update { $0.maxItems = 1 }

        XCTAssertEqual(open.language, .chinese)
        XCTAssertEqual(try engine.settings().maxItems, 300)
        XCTAssertEqual(model.settings.maxItems, 300)
        XCTAssertEqual(savedInMain.map(\.maxItems), [300])
        XCTAssertNotNil(model.error, "the refused value comes back as an error from the main process")
    }

    func testABrokenOrMissingAnswerIsAnError() throws {
        let settings = try makeEngine(self).settings()
        let gone = RemoteSettingsStore(initial: settings, send: { _ in }, receive: { nil })

        XCTAssertThrowsError(try gone.save(settings))
        XCTAssertEqual(SettingsChannel.parseReply("not json"), .failure(SettingsChannelError(message: "no answer from Supercy")))
        XCTAssertNil(SettingsChannel.parseOpen("{\"type\":\"save\"}"))
        XCTAssertTrue(SettingsChannel.handle("{}", store: EngineSettingsStore(engine: try makeEngine(self)), saved: { _ in })
            .contains("error"))
    }

    func testPinnedItemsAreExportedAndImportedThroughTheMainProcess() throws {
        let rig = try Rig(self)
        rig.controller.start()
        rig.copy("demo snippet")
        rig.scheduler.fireRepeating()
        let id = try XCTUnwrap(try rig.engine.list(kind: nil, offset: 0, limit: 1).first?.id)
        try rig.engine.setPinned(id: id, pinned: true, nowMs: demoNow + 1)
        let host = EngineSettingsStore(engine: rig.engine, clock: rig.clock)
        var pending: String?
        let remote = RemoteSettingsStore(
            initial: try rig.engine.settings(),
            send: { line in pending = SettingsChannel.handle(line, store: host, saved: { _ in }) },
            receive: { pending }
        )
        let model = try SettingsModel(store: remote, system: FakeSystem())
        let file = try temporaryDirectory(self).appendingPathComponent("pins.json")

        model.exportPins(to: file)
        XCTAssertNil(model.error)
        XCTAssertEqual(model.pinsStatus, "\(L10n.text(.pinsExported)): 1")
        XCTAssertTrue(try String(contentsOf: file, encoding: .utf8).contains("demo snippet"))

        model.importPins(from: file)
        XCTAssertNil(model.error)
        XCTAssertEqual(model.pinsStatus, "\(L10n.text(.pinsAlreadyPinned)): 1")

        try Data("not a pins file".utf8).write(to: file)
        model.importPins(from: file)
        XCTAssertNotNil(model.error)
    }

    func testAnAnswerCarriesTheIdOfItsRequest() throws {
        let host = EngineSettingsStore(engine: try makeEngine(self))
        let request = SettingsChannel.saveMessage(try host.load())

        let tagged = SettingsChannel.handle(SettingsChannel.tagged(request, id: 7), store: host, saved: { _ in })
        let untagged = SettingsChannel.handle(request, store: host, saved: { _ in })

        XCTAssertEqual(SettingsChannel.requestId(tagged), 7)
        XCTAssertNil(SettingsChannel.requestId(untagged))
        XCTAssertNotNil(try? SettingsChannel.parseReply(tagged).get(), "the id does not change the answer")
    }

    func testALateAnswerIsNotTakenForTheNextRequest() throws {
        let host = EngineSettingsStore(engine: try makeEngine(self))
        var sent: [String] = []
        let replies = SettingsReplies(write: { sent.append($0) }, timeout: 0.05)
        let first = try host.load()
        var second = first
        second.maxItems = 300

        replies.send(SettingsChannel.saveMessage(first))
        XCTAssertNil(replies.receive(), "the main process did not answer in time")
        replies.send(SettingsChannel.saveMessage(second))
        replies.deliver(SettingsChannel.handle(sent[0], store: host, saved: { _ in }))
        replies.deliver("{\"type\":\"saved\"}")
        replies.deliver(SettingsChannel.handle(sent[1], store: host, saved: { _ in }))

        let answer = try XCTUnwrap(replies.receive())
        XCTAssertEqual(try SettingsChannel.parseReply(answer).get().maxItems, 300)
        XCTAssertNotEqual(SettingsChannel.requestId(sent[0]), SettingsChannel.requestId(sent[1]))
    }

    func testAnAnswerFromAnotherThreadWakesTheWaitingRequest() throws {
        var sent: [String] = []
        let replies = SettingsReplies(write: { sent.append($0) })
        replies.send(SettingsChannel.exportPinsMessage(path: "/tmp/supercy-test/pins"))
        let id = try XCTUnwrap(SettingsChannel.requestId(sent[0]))
        let answer = SettingsChannel.tagged("{\"type\":\"exported\",\"count\":2}", id: id)

        DispatchQueue.global().asyncAfter(deadline: .now() + 0.02) { replies.deliver(answer) }

        XCTAssertEqual(replies.receive(), answer)
    }
}
