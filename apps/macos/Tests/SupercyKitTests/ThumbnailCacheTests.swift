import AppKit
import XCTest

final class ThumbnailCacheTests: XCTestCase {
    private func png(width: Int, height: Int) throws -> Data {
        let image = try XCTUnwrap(NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: width, pixelsHigh: height,
                                                   bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                                   colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0))
        return try XCTUnwrap(image.representation(using: .png, properties: [:]))
    }

    func testDecodesAtDisplaySizeNotFullSize() throws {
        let data = try png(width: 2_000, height: 1_000)

        let thumbnail = try XCTUnwrap(ThumbnailCache.decode(data, maxPixels: 80))

        XCTAssertEqual(max(thumbnail.width, thumbnail.height), 80)
        XCTAssertNil(ThumbnailCache.decode(Data("not an image".utf8), maxPixels: 80))
    }

    func testLoadsOnceAndEvictsTheLeastRecentlyUsed() throws {
        let cache = ThumbnailCache(maxEntries: 2, maxBytes: 1 << 20)
        let data = try png(width: 64, height: 64)
        var loads = 0
        let load = { () -> Data? in loads += 1; return data }

        _ = cache.thumbnail(for: "a", maxPixels: 32, load: load)
        _ = cache.thumbnail(for: "b", maxPixels: 32, load: load)
        _ = cache.thumbnail(for: "a", maxPixels: 32, load: load)
        _ = cache.thumbnail(for: "c", maxPixels: 32, load: load)
        _ = cache.thumbnail(for: "a", maxPixels: 32, load: load)
        _ = cache.thumbnail(for: "b", maxPixels: 32, load: load)

        XCTAssertEqual(loads, 4, "a stays cached; b was evicted by c and loaded again")
        XCTAssertEqual(cache.count, 2)
    }

    func testStaysWithinTheByteBudget() throws {
        let cache = ThumbnailCache(maxEntries: 100, maxBytes: 64 * 64 * 4 * 3)
        let data = try png(width: 64, height: 64)

        for n in 0..<10 { _ = cache.thumbnail(for: "\(n)", maxPixels: 64) { data } }

        XCTAssertLessThanOrEqual(cache.bytes, cache.maxBytes)
        XCTAssertLessThanOrEqual(cache.count, 3)
    }

    func testImageItemsGetThumbnailsThroughTheViewModel() throws {
        let rig = try Rig(self)
        rig.controller.start()
        rig.pasteboard.write(items: [[PasteboardEntry(type: PasteboardType.png, data: try png(width: 300, height: 200))]])
        rig.scheduler.fireRepeating()
        let model = HistoryViewModel(controller: rig.controller)

        let thumbnail = try XCTUnwrap(model.thumbnail(of: try XCTUnwrap(model.items.first), maxPixels: 60))

        XCTAssertEqual(thumbnail.width, 60)
        XCTAssertEqual(model.thumbnails.count, 1)
    }

    func testRowsGetThumbnailsDecodedOffTheMainThread() throws {
        let rig = try Rig(self)
        rig.controller.start()
        rig.pasteboard.write(items: [[PasteboardEntry(type: PasteboardType.png, data: try png(width: 300, height: 200))]])
        rig.scheduler.fireRepeating()
        let model = HistoryViewModel(controller: rig.controller)
        let item = try XCTUnwrap(model.items.first)
        let decoded = expectation(description: "decoded")

        XCTAssertNil(model.thumbnail(of: item, maxPixels: 40, ready: { decoded.fulfill() }), "the row does not wait")
        XCTAssertNil(model.thumbnail(of: item, maxPixels: 40, ready: { XCTFail("asked once") }))
        wait(for: [decoded], timeout: 5)

        XCTAssertEqual(model.thumbnail(of: item, maxPixels: 40, ready: { XCTFail("cached") })?.width, 40)
    }
}

final class StoredThumbnailTests: XCTestCase {
    private func png(width: Int, height: Int) throws -> Data {
        let image = try XCTUnwrap(NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: width, pixelsHigh: height,
                                                   bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                                   colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0))
        return try XCTUnwrap(image.representation(using: .png, properties: [:]))
    }

    func testCopiedImagesCarryASmallThumbnailAndTextDoesNot() throws {
        let pasteboard = InMemoryPasteboard()
        pasteboard.write(items: [[PasteboardEntry(type: PasteboardType.png, data: try png(width: 1_600, height: 900))]])
        let image = SnapshotReader(pasteboard: pasteboard, frontApp: FakeFrontApp()).snapshot(at: demoNow)
        pasteboard.write(items: [[PasteboardEntry(type: PasteboardType.plainText, data: Data("demo".utf8))]])
        let text = SnapshotReader(pasteboard: pasteboard, frontApp: FakeFrontApp()).snapshot(at: demoNow)

        let thumbnail = try XCTUnwrap(image.entries.first { $0.typeId == thumbnailType() }?.data)
        let decoded = try XCTUnwrap(ThumbnailCache.decode(thumbnail, maxPixels: 1_000))
        XCTAssertEqual(max(decoded.width, decoded.height), SnapshotReader.thumbnailPixels)
        XCTAssertFalse(text.entries.contains { $0.typeId == thumbnailType() })
    }

    func testTheListUsesTheStoredThumbnail() throws {
        let rig = try Rig(self)
        rig.controller.start()
        rig.pasteboard.write(items: [[PasteboardEntry(type: PasteboardType.png, data: try png(width: 1_600, height: 900))]])
        rig.scheduler.fireRepeating()
        let item = try XCTUnwrap(rig.engine.list(kind: nil, offset: 0, limit: 1).first)

        XCTAssertNotNil(try rig.engine.thumbnail(id: item.id))
        let model = HistoryViewModel(controller: rig.controller)
        XCTAssertEqual(model.thumbnail(of: item, maxPixels: 80).map { max($0.width, $0.height) }, 80)
    }
}
