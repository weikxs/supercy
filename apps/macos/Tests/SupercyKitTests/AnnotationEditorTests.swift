import AppKit
import XCTest

private func point(_ x: Float, _ y: Float) -> AnnotationPoint { AnnotationPoint(x: x, y: y) }

final class AnnotationGestureTests: XCTestCase {
    func testBoxesAreNormalizedAndShiftMakesThemSquare() {
        XCTAssertEqual(AnnotationGesture.box(from: point(50, 40), to: point(10, 10), square: false),
                       AnnotationRect(x: 10, y: 10, width: 40, height: 30))
        XCTAssertEqual(AnnotationGesture.box(from: point(10, 10), to: point(50, 20), square: true),
                       AnnotationRect(x: 10, y: 10, width: 40, height: 40))
        XCTAssertEqual(AnnotationGesture.box(from: point(10, 10), to: point(-30, 15), square: true),
                       AnnotationRect(x: -30, y: 10, width: 40, height: 40))
    }

    func testShiftSnapsLinesTo45Degrees() {
        let flat = AnnotationGesture.lineEnd(from: point(0, 0), to: point(100, 8), snap: true)
        XCTAssertEqual(flat.y, 0, accuracy: 0.001)
        XCTAssertEqual(flat.x, (100 * 100 + 8 * 8 as Float).squareRoot(), accuracy: 0.001)
        let diagonal = AnnotationGesture.lineEnd(from: point(0, 0), to: point(50, 45), snap: true)
        XCTAssertEqual(diagonal.x, diagonal.y, accuracy: 0.001)
        XCTAssertEqual(AnnotationGesture.lineEnd(from: point(0, 0), to: point(50, 45), snap: false), point(50, 45))
    }

    func testDragsMakeTheToolsShapesAndClicksMakeNone() {
        XCTAssertNil(AnnotationGesture.dragShape(.rect, from: point(10, 10), to: point(11, 11), constrain: false,
                                                 strength: 4))
        XCTAssertEqual(AnnotationGesture.dragShape(.rect, from: point(10, 10), to: point(30, 40), constrain: false,
                                                   strength: 4),
                       .rect(rect: AnnotationRect(x: 10, y: 10, width: 20, height: 30), filled: false))
        XCTAssertEqual(AnnotationGesture.dragShape(.arrow, from: point(0, 0), to: point(30, 40), constrain: false,
                                                   strength: 4),
                       .arrow(from: point(0, 0), to: point(30, 40)))
        XCTAssertEqual(AnnotationGesture.dragShape(.mosaic, from: point(0, 0), to: point(30, 40), constrain: true,
                                                   strength: 4),
                       .mosaic(rect: AnnotationRect(x: 0, y: 0, width: 30, height: 40), block: 12))
        XCTAssertNil(AnnotationGesture.dragShape(.pen, from: point(0, 0), to: point(30, 40), constrain: false,
                                                 strength: 4))
    }

    func testStrokesDropCrowdedPointsAndStayWithinTheLimit() {
        let stroke = [point(0, 0), point(0.2, 0.2), point(5, 5), point(5.1, 5), point(10, 10)]
        XCTAssertEqual(AnnotationGesture.simplified(stroke), [point(0, 0), point(5, 5), point(10, 10)])
        XCTAssertEqual(AnnotationGesture.simplified([point(3, 3)]), [point(3, 3), point(3, 3)])
        let long = (0..<20_000).map { point(Float($0) * 2, 0) }
        XCTAssertEqual(AnnotationGesture.simplified(long).count, AnnotationGesture.maximumPoints)
        XCTAssertNil(AnnotationGesture.strokeShape(.pen, points: [point(1, 1), point(1.5, 1)]))
        XCTAssertEqual(AnnotationGesture.strokeShape(.highlighter, points: [point(0, 0), point(9, 0)]),
                       .highlighter(points: [point(0, 0), point(9, 0)]))
    }

    func testStrengthMapsToMosaicAndBlurWithinTheirRanges() {
        XCTAssertEqual(AnnotationGesture.mosaicBlock(0.5), 4)
        XCTAssertEqual(AnnotationGesture.mosaicBlock(8), 24)
        XCTAssertEqual(AnnotationGesture.mosaicBlock(100), 64)
        XCTAssertEqual(AnnotationGesture.blurRadius(0.1), 2)
        XCTAssertEqual(AnnotationGesture.blurRadius(8), 20)
        XCTAssertEqual(AnnotationGesture.blurRadius(100), 50)
    }

    func testCropBoxesStayInsideTheImage() {
        XCTAssertEqual(AnnotationGesture.cropBox(from: point(-20, -20), to: point(50, 60), imageWidth: 40, imageHeight: 100),
                       AnnotationRect(x: 0, y: 0, width: 40, height: 60))
        XCTAssertNil(AnnotationGesture.cropBox(from: point(50, 50), to: point(80, 80), imageWidth: 40, imageHeight: 40))
    }

    func testResizingByAHandleMovesOnlyItsEdges() {
        let rect = AnnotationShapeKind.rect(rect: AnnotationRect(x: 10, y: 10, width: 40, height: 30), filled: false)
        guard case let .rect(moved, _)? = AnnotationGesture.resized(rect, handle: .topLeft, to: point(0, 5)) else {
            return XCTFail("a box resizes")
        }
        XCTAssertEqual(moved, AnnotationRect(x: 0, y: 5, width: 50, height: 35))
        let line = AnnotationShapeKind.line(from: point(0, 0), to: point(10, 10))
        guard case let .line(from, to)? = AnnotationGesture.resized(line, handle: .end, to: point(20, 5)) else {
            return XCTFail("a line end moves")
        }
        XCTAssertEqual(from, point(0, 0))
        XCTAssertEqual(to, point(20, 5))
        XCTAssertNil(AnnotationGesture.resized(line, handle: .topLeft, to: point(1, 1)))
    }
}

final class AnnotationToolTests: XCTestCase {
    func testEveryToolHasItsOwnKeyAndName() {
        let keys = AnnotationTool.allCases.map(\.key)
        XCTAssertEqual(Set(keys).count, keys.count)
        for tool in AnnotationTool.allCases {
            XCTAssertEqual(AnnotationTool.tool(forKey: tool.key.uppercased()), tool)
            XCTAssertFalse(L10n.text(tool.titleKey, .english).isEmpty)
            XCTAssertFalse(L10n.text(tool.titleKey, .chinese).isEmpty)
        }
        XCTAssertNil(AnnotationTool.tool(forKey: "z"))
    }
}

final class AnnotationPaletteTests: XCTestCase {
    func testChoicesAreClampedAndMakeTheStyle() {
        let palette = AnnotationPalette(colorIndex: 99, widthIndex: -3, fontSizeIndex: 2)
        XCTAssertEqual(palette.colorIndex, AnnotationPalette.colors.count - 1)
        XCTAssertEqual(palette.widthIndex, 0)
        XCTAssertEqual(palette.style, AnnotationStyle(color: AnnotationPalette.colors.last!, strokeWidth: 2, opacity: 1))
        XCTAssertEqual(palette.fontSize, AnnotationPalette.fontSizes[2])
    }

    func testASelectedShapesStyleShowsInThePalette() {
        let blue = AnnotationPalette.colors[4]
        let style = AnnotationStyle(color: blue, strokeWidth: 8, opacity: 1)
        let matched = AnnotationPalette().matching(style)
        XCTAssertEqual(matched.colorIndex, 4)
        XCTAssertEqual(matched.widthIndex, 2)
        let odd = AnnotationStyle(color: AnnotationColor(r: 1, g: 2, b: 3, a: 255), strokeWidth: 5, opacity: 1)
        XCTAssertEqual(AnnotationPalette(colorIndex: 1, widthIndex: 0).matching(odd), AnnotationPalette(colorIndex: 1, widthIndex: 0))
    }
}

final class AnnotationViewportTests: XCTestCase {
    func testTheImageIsFittedNeverEnlargedAndCentred() {
        // A Retina screenshot of 400 × 300 points in a big view: shown at 100 %.
        let natural = AnnotationViewport(imagePixels: CGSize(width: 800, height: 600), imageScale: 2,
                                         bounds: CGSize(width: 1000, height: 800), margin: 10)
        XCTAssertEqual(natural.displayScale, 0.5)
        XCTAssertEqual(natural.origin, CGPoint(x: 300, y: 250))
        // Too large: fitted into the room left by the margins.
        let fitted = AnnotationViewport(imagePixels: CGSize(width: 4000, height: 1000), imageScale: 2,
                                        bounds: CGSize(width: 1020, height: 800), margin: 10)
        XCTAssertEqual(fitted.displayScale, 0.25)
    }

    func testViewAndImageCoordinatesRoundTrip() {
        let port = AnnotationViewport(imagePixels: CGSize(width: 800, height: 600), imageScale: 2,
                                      bounds: CGSize(width: 1000, height: 800), margin: 10)
        let image = port.imagePoint(CGPoint(x: 350, y: 300))
        XCTAssertEqual(image, point(100, 100))
        XCTAssertEqual(port.viewPoint(image), CGPoint(x: 350, y: 300))
        XCTAssertEqual(port.viewRect(AnnotationRect(x: 0, y: 0, width: 800, height: 600)), port.imageRect)
    }
}

final class AnnotationHandlesTests: XCTestCase {
    func testLinesHaveEndsBoxesHaveEightGripsTextAndStepsNone() {
        let arrow = AnnotationShapeKind.arrow(from: point(0, 0), to: point(10, 0))
        XCTAssertEqual(AnnotationHandles.handles(of: arrow).map(\.0), [.start, .end])
        let rect = AnnotationShapeKind.rect(rect: AnnotationRect(x: 0, y: 0, width: 20, height: 10), filled: false)
        XCTAssertEqual(AnnotationHandles.handles(of: rect).count, 8)
        XCTAssertEqual(AnnotationHandles.handle(at: point(19, 11), of: rect, tolerance: 2), .bottomRight)
        XCTAssertNil(AnnotationHandles.handle(at: point(10, 5), of: rect, tolerance: 2))
        XCTAssertTrue(AnnotationHandles.handles(of: .step(center: point(1, 1), number: 1)).isEmpty)
        let pen = AnnotationShapeKind.pen(points: [point(5, 9), point(1, 2), point(8, 4)])
        XCTAssertEqual(AnnotationHandles.box(of: pen), AnnotationRect(x: 1, y: 2, width: 7, height: 7))
    }
}

final class AnnotationDocumentFlowTests: XCTestCase {
    /// The flow the editor drives: gestures become commands, undo and export work, and the
    /// export is a PNG of the cropped size.
    func testGesturesBecomeCommandsAndTheExportIsCropped() throws {
        let image = try XCTUnwrap(makeTestImage(width: 80, height: 60) { _, _ in (240, 240, 240) })
        let png = try XCTUnwrap(CaptureImage.png(image))
        let document = try AnnotationDocument.fromPng(png: png, scale: 2)
        let palette = AnnotationPalette()
        let kind = try XCTUnwrap(AnnotationGesture.dragShape(.rect, from: point(5, 5), to: point(40, 30),
                                                             constrain: false, strength: palette.width))
        let id = try XCTUnwrap(try document.apply(command: .add(kind: kind, style: palette.style)))
        XCTAssertEqual(document.hitTest(point: point(5, 17)), id)
        _ = try document.apply(command: .crop(rect: AnnotationGesture.cropBox(from: point(0, 0), to: point(50, 40),
                                                                               imageWidth: 80, imageHeight: 60)))
        let exported = try document.export(format: .png)
        let source = try XCTUnwrap(CGImageSourceCreateWithData(exported as CFData, nil))
        let result = try XCTUnwrap(CGImageSourceCreateImageAtIndex(source, 0, nil))
        XCTAssertEqual(result.width, 50)
        XCTAssertEqual(result.height, 40)
        XCTAssertTrue(document.undo())
        XCTAssertNil(document.crop())
    }

    func testTheEditorFontCoversChineseWhenTheMacHasOne() throws {
        guard let font = AnnotationFont.load() else { throw XCTSkip("no Chinese-capable system font") }
        let document = try AnnotationDocument.fromPng(
            png: try XCTUnwrap(CaptureImage.png(try XCTUnwrap(makeTestImage(width: 10, height: 10) { _, _ in (0, 0, 0) }))),
            scale: 1)
        XCTAssertNoThrow(try document.setFont(font: font.data, index: font.index))
        let glyphs = CTFontGetGlyphsForCharacters
        var characters: [UniChar] = Array("标注".utf16)
        var found = [CGGlyph](repeating: 0, count: characters.count)
        XCTAssertTrue(glyphs(font.ctFont(size: 12), &characters, &found, characters.count))
    }
}

final class HistoryAnnotateTests: XCTestCase {
    func testAnnotateOpensImageItemsOnly() throws {
        let rig = try Rig(self)
        rig.controller.start()
        rig.copy("plain text")
        rig.scheduler.fireRepeating()
        let model = HistoryViewModel(controller: rig.controller)
        var opened = 0
        model.onAnnotateImage = { _ in opened += 1 }
        XCTAssertFalse(model.perform(.edit, nowMs: demoNow))

        let png = try XCTUnwrap(CaptureImage.png(try XCTUnwrap(makeTestImage(width: 4, height: 4) { _, _ in (1, 2, 3) })))
        rig.controller.recordImage(png: png, width: 4, height: 4, origin: .screenshot, copy: false)
        model.refresh()
        model.selectedIndex = 0
        XCTAssertTrue(model.perform(.edit, nowMs: demoNow))
        XCTAssertEqual(opened, 1)
    }

    func testAnEditedImageOpensWithItsShapesToBeChangedAgain() throws {
        let rig = try Rig(self)
        rig.controller.start()
        let base = try XCTUnwrap(CaptureImage.png(try XCTUnwrap(makeTestImage(width: 8, height: 8) { _, _ in (4, 5, 6) })))
        let document = try AnnotationDocument.fromPng(png: base, scale: 2)
        let source = SavedAnnotation(basePng: base, scale: 2, document: try document.save())
        let edited = try XCTUnwrap(CaptureImage.png(try XCTUnwrap(makeTestImage(width: 8, height: 8) { _, _ in (7, 7, 7) })))
        rig.controller.recordImage(png: edited, width: 8, height: 8, origin: .edited, copy: false, annotation: source)
        let model = HistoryViewModel(controller: rig.controller)
        var plain = 0
        var saved: SavedAnnotation?
        model.onAnnotateImage = { _ in plain += 1 }
        model.onAnnotateSaved = { saved = $0 }
        model.refresh()
        model.selectedIndex = 0

        XCTAssertTrue(model.perform(.edit, nowMs: demoNow))

        XCTAssertEqual(plain, 0)
        XCTAssertEqual(saved?.basePng, base)
        XCTAssertEqual(saved?.scale, 2)
    }
}

final class RecordImageTests: XCTestCase {
    func testScreenshotsAndEditsAreRecordedEvenWhilePausedAndNamedInTheInterface() throws {
        let rig = try Rig(self)
        rig.controller.start()
        rig.controller.pause(minutes: nil)
        let png = try XCTUnwrap(CaptureImage.png(try XCTUnwrap(makeTestImage(width: 6, height: 4) { _, _ in (9, 8, 7) })))

        rig.controller.recordImage(png: png, width: 6, height: 4, origin: .edited, copy: true)

        let item = try XCTUnwrap(rig.engine.list(kind: nil, offset: 0, limit: 5).first)
        XCTAssertEqual(item.kind, .image)
        XCTAssertEqual(item.sourceBundleId, annotationSourceId())
        L10n.language = .chinese
        defer { L10n.language = .english }
        XCTAssertTrue(RowPresentation.details(for: item).contains("Supercy 标注"))
        XCTAssertEqual(rig.pasteboard.readItems().first?.first?.type, PasteboardType.png)
    }
}

final class AnnotationRedrawTests: XCTestCase {
    private let style = AnnotationStyle(color: AnnotationColor(r: 255, g: 0, b: 0, a: 255), strokeWidth: 6, opacity: 1)

    private func shape(_ id: UInt64, _ kind: AnnotationShapeKind) -> AnnotationShape {
        AnnotationShape(id: id, kind: kind, style: style)
    }

    private func mosaic(_ x: Float, _ y: Float, _ size: Float) -> AnnotationShapeKind {
        .mosaic(rect: AnnotationRect(x: x, y: y, width: size, height: size), block: 8)
    }

    /// The preview's boxes hold what the core draws, so a partial redraw never cuts a shape.
    func testDrawnBoxesHoldTheCoresBounds() throws {
        let image = try XCTUnwrap(makeTestImage(width: 200, height: 160) { _, _ in (240, 240, 240) })
        let document = try AnnotationDocument.fromPng(png: try XCTUnwrap(CaptureImage.png(image)), scale: 2)
        let preview = AnnotationPreview(constants: annotationStyleConstants(), scale: 2, font: nil)
        let kinds: [AnnotationShapeKind] = [
            .rect(rect: AnnotationRect(x: 20, y: 20, width: 60, height: 40), filled: false),
            .ellipse(rect: AnnotationRect(x: 30, y: 30, width: 50, height: 20), filled: true),
            .line(from: point(10, 10), to: point(90, 70)),
            .arrow(from: point(100, 100), to: point(102, 101)),
            .pen(points: [point(10, 100), point(40, 120), point(60, 90)]),
            .highlighter(points: [point(100, 20), point(150, 30)]),
            .step(center: point(150, 120), number: 1),
            mosaic(120, 40, 30),
        ]
        for kind in kinds {
            let id = try XCTUnwrap(try document.apply(command: .add(kind: kind, style: style)))
            let core = try XCTUnwrap(document.selectionBounds(shapeIds: [id]))
            let drawn = try XCTUnwrap(preview.drawnBox(kind, style: style))
            XCTAssertTrue(drawn.contains(cgRect(core)), "\(kind): \(drawn) does not hold \(core)")
        }
        XCTAssertNil(preview.drawnBox(.text(origin: point(0, 0), text: "a", fontSize: 12), style: style))
    }

    func testOnlyEffectsAnEditReachesAreStale() {
        let near = shape(1, mosaic(0, 0, 20))
        let far = shape(2, mosaic(100, 100, 20))
        let pen = shape(3, .pen(points: [point(30, 30), point(40, 40)]))
        let box: (AnnotationShape) -> CGRect? = { cgRect(AnnotationHandles.box(of: $0.kind)!).insetBy(dx: -2, dy: -2) }
        // Moving the pen next to the first mosaic reaches it, not the far one.
        let moved = shape(3, .pen(points: [point(15, 15), point(40, 40)]))
        XCTAssertEqual(AnnotationEffects.stale(before: [near, far, pen], after: [near, far, moved], box: box), [1])
        // An edit far from both reaches neither; no edit reaches nothing.
        let away = shape(3, .pen(points: [point(50, 50), point(60, 60)]))
        XCTAssertEqual(AnnotationEffects.stale(before: [near, far, pen], after: [near, far, away], box: box), [])
        XCTAssertEqual(AnnotationEffects.stale(before: [near, far], after: [near, far], box: box), [])
        // A removed or changed effect is stale itself.
        XCTAssertEqual(AnnotationEffects.stale(before: [near, far], after: [near], box: box), [2])
    }

    func testOverlappingEffectsGoStaleTogether() {
        let first = shape(1, mosaic(0, 0, 20))
        let second = shape(2, mosaic(15, 15, 20))
        let third = shape(3, mosaic(80, 80, 10))
        let line = shape(4, .line(from: point(30, 30), to: point(34, 34)))
        let moved = shape(4, .line(from: point(31, 30), to: point(34, 34)))
        let box: (AnnotationShape) -> CGRect? = { cgRect(AnnotationHandles.box(of: $0.kind)!) }
        XCTAssertEqual(AnnotationEffects.stale(before: [first, second, third, line],
                                               after: [first, second, third, moved], box: box), [1, 2])
    }

    func testAChangedShapeWithoutABoxMakesEveryEffectStale() {
        let effect = shape(1, mosaic(0, 0, 20))
        let text = shape(2, .text(origin: point(90, 90), text: "a", fontSize: 12))
        let edited = shape(2, .text(origin: point(90, 90), text: "ab", fontSize: 12))
        let stale = AnnotationEffects.stale(before: [effect, text], after: [effect, edited]) { _ in nil }
        XCTAssertEqual(stale, [1])
    }
}
