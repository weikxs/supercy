import AppKit
import XCTest

final class KitHelperTests: XCTestCase {
    func testClampingKeepsValuesInRangeAndTheHighBoundWinsWhenTheyCross() {
        XCTAssertEqual(5.clamped(to: 0...3), 3)
        XCTAssertEqual((-2).clamped(to: 0...3), 0)
        XCTAssertEqual(CGFloat(1.5).clamped(to: 1...2), 1.5)
        XCTAssertEqual(7.clamped(between: 10, and: 4), 4)
    }

    func testKeyCodesNameTheShortcutKeysAndTheNumbers() throws {
        XCTAssertEqual(try XCTUnwrap(Shortcut(text: "cmd+v")).carbonKeyCode, UInt32(KeyCode.v))
        XCTAssertEqual(Shortcut.key(forKeyCode: KeyCode.space), "space")
        XCTAssertEqual(KeyCommand.from(keyCode: KeyCode.digit5, modifiers: .command), .selectNumber(5))
        XCTAssertNil(KeyCommand.from(keyCode: KeyCode.digit0, modifiers: .command))
        XCTAssertEqual(KeyCommand.from(keyCode: KeyCode.escape, modifiers: [.capsLock, .function]), .close)
        XCTAssertEqual(NSEvent.ModifierFlags([.command, .capsLock, .numericPad]).intersection(.shortcutRelevant),
                       .command)
    }

    func testPasteUsesTheKeyThatTypesVOnTheCurrentLayout() {
        // Dvorak: the US "." key (47) types v; the US V key types k.
        let dvorak: [UInt16: String] = [KeyCode.v: "k", 47: "v"]
        let us: [UInt16: String] = [KeyCode.v: "v", 47: "."]
        let none: [UInt16: String] = [KeyCode.v: "м"]

        XCTAssertEqual(LayoutKey.code(typing: "v", fallback: KeyCode.v) { dvorak[$0] }, 47)
        XCTAssertEqual(LayoutKey.code(typing: "v", fallback: KeyCode.v) { us[$0] }, KeyCode.v)
        XCTAssertEqual(LayoutKey.code(typing: "v", fallback: KeyCode.v) { none[$0] }, KeyCode.v,
                       "a layout without the letter keeps the US key")
        XCTAssertEqual(LayoutKey.code(typing: "v", fallback: KeyCode.v) { $0 == 47 ? "V" : nil }, 47)
    }

    func testRowsHintTheFirstNineNumbersAndShareTheirFonts() {
        XCTAssertEqual(RowPresentation.numberHint(index: 0), "⌘1")
        XCTAssertEqual(RowPresentation.numberHint(index: 8), "⌘9")
        XCTAssertEqual(RowPresentation.numberHint(index: 9), "")
        XCTAssertTrue(RowPresentation.fonts(ofSize: 13).regular === RowPresentation.fonts(ofSize: 13).regular)
        XCTAssertTrue(RowPresentation.fonts(ofSize: 13).bold.fontDescriptor.symbolicTraits.contains(.bold))
    }

    func testColoursConvertToSRGB() throws {
        let red = AnnotationColor(r: 255, g: 0, b: 0, a: 255)
        XCTAssertEqual(red.cgColor(alpha: 0.5).components, [1, 0, 0, 0.5])
        let grey = try XCTUnwrap(PixelColor(red: 51, green: 51, blue: 51).nsColor.usingColorSpace(.sRGB))
        XCTAssertEqual(grey.redComponent, 0.2, accuracy: 0.001)
        XCTAssertEqual(grey.alphaComponent, 1)
    }
}

final class ShortcutTests: XCTestCase {

    func testParsesShowsAndConvertsToCarbon() throws {
        let history = try XCTUnwrap(Shortcut(text: "shift+cmd+v"))
        let capture = try XCTUnwrap(Shortcut(text: "cmd+shift+2"))

        XCTAssertEqual(history.display, "⇧⌘V")
        XCTAssertEqual(history.carbonKeyCode, 9)
        XCTAssertEqual(history.carbonModifiers, (1 << 8) | (1 << 9))
        XCTAssertEqual(capture.text, "shift+cmd+2")
        XCTAssertEqual(Shortcut(text: "f5")?.display, "F5")
    }

    func testRefusesBareKeysUnknownKeysAndRepeatedModifiers() {
        XCTAssertNil(Shortcut(text: "v"))
        XCTAssertNil(Shortcut(text: "cmd+§"))
        XCTAssertNil(Shortcut(text: "cmd+cmd+v"))
        XCTAssertNil(Shortcut(text: "hyper+v"))
        XCTAssertNil(Shortcut(text: ""))
    }
}

final class L10nTests: XCTestCase {
    func testEveryTextExistsInBothLanguages() {
        for key in L10nKey.allCases {
            XCTAssertFalse(L10n.english[key, default: ""].isEmpty, "English text missing for \(key)")
            XCTAssertFalse(L10n.chinese[key, default: ""].isEmpty, "Chinese text missing for \(key)")
        }
    }

    func testLanguageFollowsTheSettingOrTheSystem() {
        XCTAssertEqual(UILanguage.resolve(.system, preferred: ["zh-Hans-CN"]), .chinese)
        XCTAssertEqual(UILanguage.resolve(.system, preferred: ["zh-CN"]), .chinese)
        XCTAssertEqual(UILanguage.resolve(.system, preferred: ["de-DE"]), .english)
        XCTAssertEqual(UILanguage.resolve(.system, preferred: ["en-AE", "zh-Hans-AE"]), .english)
        XCTAssertEqual(UILanguage.resolve(.system, preferred: ["ja-JP", "zh-Hans-CN"]), .chinese)
        XCTAssertEqual(UILanguage.resolve(.system, preferred: ["zh-Hant-TW"]), .english)
        XCTAssertEqual(UILanguage.resolve(.system, preferred: []), .english)
        XCTAssertEqual(UILanguage.resolve(.simplifiedChinese, preferred: ["en"]), .chinese)
        XCTAssertEqual(UILanguage.resolve(.english, preferred: ["zh-Hans"]), .english)
        XCTAssertEqual(L10n.text(.delete, .chinese), "删除")
    }
}

final class LaunchOptionsTests: XCTestCase {
    private let standard = URL(fileURLWithPath: "/var/empty/Supercy")

    private func parse(_ arguments: [String], _ environment: [String: String]) -> Result<LaunchOptions, LaunchOptions.Problem> {
        LaunchOptions.parse(arguments: ["Supercy"] + arguments, environment: environment, defaultDataDirectory: standard)
    }

    func testNormalLaunchUsesTheStandardDirectoryAndEverything() throws {
        let options = try parse([], [:]).get()

        XCTAssertEqual(options, LaunchOptions(mode: .normal, dataDirectory: standard))
        XCTAssertTrue(options.mode.usesLoginKeychain && options.mode.allowsLoginItem && options.mode.allowsScreenCapture)
    }

    func testIsolatedLaunchNeedsADataDirectoryUnderTmpAndNeverReadsThePasteboard() throws {
        let ok = try parse(["--isolated"], ["SUPERCY_DATA_DIR": "/tmp/supercy/data"]).get()

        XCTAssertEqual(ok.mode, .isolated)
        XCTAssertFalse(ok.mode.readsSystemPasteboard || ok.mode.usesLoginKeychain || ok.mode.registersGlobalShortcut)
        XCTAssertFalse(ok.mode.allowsScreenCapture, "the isolated mode never looks at the screen")
        XCTAssertEqual(parse(["--isolated"], [:]), .failure(.needsTemporaryDataDirectory))
        XCTAssertEqual(parse(["--isolated"], ["SUPERCY_DATA_DIR": "/var/data"]), .failure(.needsTemporaryDataDirectory))
        XCTAssertEqual(parse(["--isolated"], ["SUPERCY_DATA_DIR": "/tmp/../var"]), .failure(.needsTemporaryDataDirectory))
    }

    func testTrialUsesThePasteboardButNeverTheKeychainOrLoginItems() throws {
        let environment = ["SUPERCY_DATA_DIR": "/tmp/supercy/data", "HOME": "/tmp/supercy/home",
                           "CFFIXED_USER_HOME": "/tmp/supercy/home"]
        let trial = try parse(["--trial"], environment).get()

        XCTAssertEqual(trial, LaunchOptions(mode: .trial, dataDirectory: URL(fileURLWithPath: "/tmp/supercy/data", isDirectory: true)))
        XCTAssertTrue(trial.mode.readsSystemPasteboard && trial.mode.registersGlobalShortcut && trial.mode.allowsScreenCapture)
        XCTAssertFalse(trial.mode.usesLoginKeychain || trial.mode.allowsLoginItem)
    }

    func testTrialRefusesDataOrHomeOutsideTmpAndBothModesAtOnce() {
        let data = ["SUPERCY_DATA_DIR": "/tmp/supercy/data"]

        XCTAssertEqual(parse(["--trial"], ["HOME": "/tmp/supercy/home"]), .failure(.needsTemporaryDataDirectory))
        XCTAssertEqual(parse(["--trial"], data), .failure(.trialNeedsTemporaryHome))
        XCTAssertEqual(parse(["--trial"], data.merging(["HOME": "/var/empty"]) { $1 }), .failure(.trialNeedsTemporaryHome))
        XCTAssertEqual(parse(["--trial"], data.merging(["HOME": "/tmp/supercy/home", "CFFIXED_USER_HOME": "/var/empty"]) { $1 }),
                       .failure(.trialNeedsTemporaryHome))
        XCTAssertEqual(parse(["--trial", "--isolated"], data), .failure(.conflictingModes))
    }

    func testTheTrialNeverRegistersALoginItem() {
        let base = FakeSystem()
        base.isAccessibilityTrusted = true
        let trial = TrialSystemIntegration(base: base)

        trial.launchAtLogin = true

        XCTAssertFalse(trial.launchAtLogin)
        XCTAssertFalse(base.launchAtLogin)
        XCTAssertTrue(trial.isAccessibilityTrusted)
    }

    func testTheTrialPassesTheScreenRecordingPermissionThrough() {
        let base = FakeSystem()
        let trial = TrialSystemIntegration(base: base)

        XCTAssertFalse(trial.isScreenCaptureAllowed)
        base.isScreenCaptureAllowed = true
        trial.openScreenCaptureSettings()

        XCTAssertTrue(trial.isScreenCaptureAllowed)
        XCTAssertEqual(base.openedScreenCaptureSettings, 1)
    }
}

final class PreviewFormatterTests: XCTestCase {
    func testTitlesAreOneLineAndSpecialCharactersCanBeShown() {
        XCTAssertEqual(PreviewFormatter.title("line one\nline\ttwo  ", showSpecialChars: false), "line one line two")
        XCTAssertEqual(PreviewFormatter.title("a b\tc\n", showSpecialChars: true), "a·b⇥c↩")
        XCTAssertEqual(PreviewFormatter.title(String(repeating: "x", count: 200), showSpecialChars: false).count, 200,
                       "rows cut the title to the user's length")
        let crlf = PreviewFormatter.title("a\r\nb", showSpecialChars: false)
        XCTAssertEqual(crlf.utf16.count, "a\r\nb".utf16.count, "highlight ranges after a CRLF stay in place")
        XCTAssertEqual(PreviewFormatter.title("a\r\nb", showSpecialChars: true).utf16.count, 4)
    }

    func testObjectReplacementAndControlCharactersAreNeverRendered() {
        // Several U+FFFC in a title hang CoreText in other clipboard managers; NUL and escape
        // codes have no glyph. Each becomes one visible symbol, so highlight ranges stay valid.
        let raw = "a\u{FFFC}\u{FFFC}\u{FFFC}b\u{0}c\u{1B}[0md\u{7F}"
        let title = PreviewFormatter.title(raw, showSpecialChars: false)
        XCTAssertEqual(title, "a□□□b□c□[0md□")
        XCTAssertEqual(title.count, raw.count)
        XCTAssertEqual(PreviewFormatter.displayable("line\nnext\ttab\u{FFFC}"), "line\nnext\ttab□")
        let long = String(repeating: "\u{FFFC}", count: 5_000)
        XCTAssertFalse(PreviewFormatter.displayable(long).contains("\u{FFFC}"))
    }

    func testHighlightsMarkTheMatchedRangesInBold() {
        let attributed = RowPresentation.highlighted("Hello from Supercy", matches: [TextRange(location: 6, length: 4),
                                                                                       TextRange(location: 40, length: 2)],
                                                     fontSize: 13)
        var bold: [String] = []
        attributed.enumerateAttribute(.font, in: NSRange(location: 0, length: attributed.length)) { value, range, _ in
            if let font = value as? NSFont, font.fontDescriptor.symbolicTraits.contains(.bold) {
                bold.append((attributed.string as NSString).substring(with: range))
            }
        }

        XCTAssertEqual(bold, ["from"])
    }

    func testRowHintsAndDetails() throws {
        let rig = try Rig(self)
        rig.controller.start()
        rig.copy("demo")
        rig.scheduler.fireRepeating()
        let item = try XCTUnwrap(rig.engine.list(kind: nil, offset: 0, limit: 1).first)

        XCTAssertEqual(RowPresentation.hint(for: item, index: 0), "⌘1")
        XCTAssertEqual(RowPresentation.hint(for: item, index: 9), "")
        XCTAssertTrue(RowPresentation.details(for: item).contains("Demo Editor"))
        XCTAssertEqual(RowPresentation.symbol(.url), "link")
    }
}

final class SettingsModelTests: XCTestCase {
    func testValidChangesAreSavedAndInvalidOnesReportedAndUndone() throws {
        let engine = try makeEngine(self)
        let model = try SettingsModel(engine: engine, system: FakeSystem())
        var saved = 0
        model.onSaved = { _ in saved += 1 }

        model.update { $0.maxItems = 200 }
        model.update { $0.maxItems = 1 }

        XCTAssertEqual(try engine.settings().maxItems, 200)
        XCTAssertEqual(model.settings.maxItems, 200)
        XCTAssertNotNil(model.error)
        XCTAssertEqual(saved, 1)
    }

    func testListsAddAndRemoveAndPatternsAreChecked() throws {
        let engine = try makeEngine(self)
        let model = try SettingsModel(engine: engine, system: FakeSystem())

        model.add("  com.example.notes ", to: \.ignoredApps)
        model.add("com.example.notes", to: \.ignoredApps)
        model.add("^otp", to: \.ignorePatterns)
        model.remove("com.1password.1password", from: \.ignoredApps)

        let settings = try engine.settings()
        XCTAssertEqual(settings.ignoredApps.filter { $0 == "com.example.notes" }.count, 1)
        XCTAssertFalse(settings.ignoredApps.contains("com.1password.1password"))
        XCTAssertEqual(settings.ignorePatterns, ["^otp"])
        XCTAssertNotNil(model.patternProblem("("))
        XCTAssertNil(model.patternProblem("^otp"))
    }

    func testLaunchAtLoginGoesToTheSystem() throws {
        let system = FakeSystem()
        let model = try SettingsModel(engine: try makeEngine(self), system: system)

        model.launchAtLogin = true

        XCTAssertTrue(system.launchAtLogin)
    }
}

final class FileKeystoreTests: XCTestCase {
    func testKeepsTheKeyAcrossInstancesSoAnIsolatedRelaunchReopensTheHistory() throws {
        let dir = try temporaryDirectory(self)
        // The first engine lives only inside this closure, so its lock is released before reopening.
        let id: String? = try {
            let first = try reopen(dir)
            return try first.ingest(snapshot: ClipboardSnapshot(
                entries: [ClipEntry(typeId: PasteboardType.plainText, data: Data("kept".utf8), size: 4)],
                frontApp: nil, capturedAtMs: demoNow)).outcome.storedID
        }()

        let reopened = try reopen(dir)

        XCTAssertEqual(try reopened.list(kind: nil, offset: 0, limit: 10).map(\.id), [try XCTUnwrap(id)])
        let mode = try FileManager.default.attributesOfItem(atPath: dir.appendingPathComponent("isolated-keystore-data-key").path)[.posixPermissions] as? Int
        XCTAssertEqual(mode, 0o600)
    }

    private func reopen(_ dir: URL) throws -> SupercyEngine {
        try SupercyEngine.open(dataDir: dir.path, keystore: FileKeystore(directory: dir), nowMs: demoNow)
    }
}

extension IngestOutcome {
    var storedID: String? {
        if case let .stored(id, _) = self { return id }
        return nil
    }
}
