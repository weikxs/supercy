import CoreGraphics
import XCTest

final class PinArchiveTests: XCTestCase {
    func testPinsSurviveTheArchiveWithTheirPlaceZoomAndOpacity() throws {
        let png = try XCTUnwrap(CaptureImage.png(try XCTUnwrap(makeTestImage(width: 4, height: 2) { _, _ in (5, 6, 7) })))
        let pin = PinArchive.Pin(png: png, frame: CGRect(x: 100, y: 200, width: 40, height: 20), scale: 2, zoom: 1.5,
                                 opacity: 0.6)

        let back = PinArchive.decode(try XCTUnwrap(PinArchive.encode([pin])))

        XCTAssertEqual(back, [pin])
        XCTAssertEqual(back.first?.image?.width, 4)
        XCTAssertEqual(back.first?.frame, CGRect(x: 100, y: 200, width: 40, height: 20))
    }

    func testDamagedOrOddArchivesGiveNoPins() throws {
        XCTAssertTrue(PinArchive.decode(Data("not an archive".utf8)).isEmpty)
        let flat = PinArchive.Pin(png: Data(), frame: CGRect(x: 0, y: 0, width: 0, height: 5), scale: 2, zoom: 1, opacity: 1)
        XCTAssertTrue(PinArchive.decode(try XCTUnwrap(PinArchive.encode([flat]))).isEmpty)
        XCTAssertNil(flat.image)
    }

    func testRowTitlesAreCutToTheSetting() {
        XCTAssertEqual(RowPresentation.cut("abcdefghij", to: 5), "abcd…")
        XCTAssertEqual(RowPresentation.cut("abc", to: 5), "abc")
        XCTAssertEqual(RowPresentation.cut("abc", to: 0), "abc")
    }

    func testOnlyTheSaveStartedLastIsKept() {
        var generation = SaveGeneration()
        let older = generation.next()
        let newer = generation.next()

        XCTAssertTrue(generation.isLatest(newer))
        XCTAssertFalse(generation.isLatest(older), "an older archive finishing last is dropped")
        _ = generation.next() // a save at quit outdates both
        XCTAssertFalse(generation.isLatest(newer))
    }
}
