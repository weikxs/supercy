import CoreGraphics
import XCTest

final class RotationTests: XCTestCase {
    /// 3 × 2 pixels: red top-left, blue bottom-left, the rest white.
    private func corners() throws -> CGImage {
        try XCTUnwrap(makeTestImage(width: 3, height: 2) { x, y in
            switch (x, y) {
            case (0, 0): return (255, 0, 0)
            case (0, 1): return (0, 0, 255)
            default: return (255, 255, 255)
            }
        })
    }

    func testClockwiseTurnsPutTheBottomLeftCornerOnTop() throws {
        let turned = try XCTUnwrap(CaptureImage.rotated(try corners(), quarterTurns: 1))
        XCTAssertEqual(turned.width, 2)
        XCTAssertEqual(turned.height, 3)
        XCTAssertEqual(CaptureImage.color(of: turned, x: 0, y: 0)?.hex, "#0000FF")
        XCTAssertEqual(CaptureImage.color(of: turned, x: 1, y: 0)?.hex, "#FF0000")
    }

    func testCounterClockwiseUndoesClockwiseAndFourTurnsAreNone() throws {
        let image = try corners()
        let back = try XCTUnwrap(CaptureImage.rotated(try XCTUnwrap(CaptureImage.rotated(image, quarterTurns: 1)),
                                                      quarterTurns: -1))
        XCTAssertEqual(CaptureImage.color(of: back, x: 0, y: 0)?.hex, "#FF0000")
        XCTAssertEqual(CaptureImage.color(of: back, x: 0, y: 1)?.hex, "#0000FF")
        XCTAssertTrue(CaptureImage.rotated(image, quarterTurns: 4) === image)
        let half = try XCTUnwrap(CaptureImage.rotated(image, quarterTurns: 2))
        XCTAssertEqual(CaptureImage.color(of: half, x: 2, y: 1)?.hex, "#FF0000")
    }
}
