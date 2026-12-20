import Foundation

/// Turns a finished drag, click or stroke on the editor canvas into the shape the core stores.
/// Everything is in base-image pixels; style sizes are points, as the core expects.
public enum AnnotationGesture {
    /// A drag shorter than this (pixels) is a click, not a box or a line.
    static let minimumDrag: Float = 3
    /// Pen and highlighter points closer than this (pixels) to the previous one are dropped.
    static let minimumStep: Float = 1
    /// Points of one stroke, at most (the core refuses more).
    static let maximumPoints = 10_000

    /// The box between two corners; with `square` its sides are equal, anchored at `start`.
    public static func box(from start: AnnotationPoint, to end: AnnotationPoint, square: Bool) -> AnnotationRect {
        var dx = end.x - start.x
        var dy = end.y - start.y
        if square {
            let side = max(abs(dx), abs(dy))
            dx = dx < 0 ? -side : side
            dy = dy < 0 ? -side : side
        }
        return AnnotationRect(x: min(start.x, start.x + dx), y: min(start.y, start.y + dy), width: abs(dx), height: abs(dy))
    }

    /// The end of a line from `start`; with `snap` it turns to the nearest multiple of 45°.
    public static func lineEnd(from start: AnnotationPoint, to end: AnnotationPoint, snap: Bool) -> AnnotationPoint {
        guard snap else { return end }
        let dx = end.x - start.x
        let dy = end.y - start.y
        let length = (dx * dx + dy * dy).squareRoot()
        let step = Float.pi / 4
        let angle = (atan2(dy, dx) / step).rounded() * step
        return AnnotationPoint(x: start.x + length * cos(angle), y: start.y + length * sin(angle))
    }

    /// A stroke with points too close together dropped, never more than the core accepts.
    public static func simplified(_ points: [AnnotationPoint]) -> [AnnotationPoint] {
        var kept: [AnnotationPoint] = []
        for point in points {
            if let last = kept.last, distance(last, point) < minimumStep { continue }
            kept.append(point)
            if kept.count == maximumPoints { break }
        }
        if kept.count == 1, let first = kept.first { kept.append(first) }
        return kept
    }

    /// The shape a drag from `start` to `end` makes with `tool`, or `nil` when the drag is
    /// too short. `constrain` is Shift: squares, circles and 45° lines.
    public static func dragShape(_ tool: AnnotationTool, from start: AnnotationPoint, to end: AnnotationPoint,
                                 constrain: Bool, strength: Float) -> AnnotationShapeKind? {
        guard distance(start, end) >= minimumDrag else { return nil }
        let rect = box(from: start, to: end, square: constrain)
        switch tool {
        case .rect: return .rect(rect: rect, filled: false)
        case .ellipse: return .ellipse(rect: rect, filled: false)
        case .line: return .line(from: start, to: lineEnd(from: start, to: end, snap: constrain))
        case .arrow: return .arrow(from: start, to: lineEnd(from: start, to: end, snap: constrain))
        case .mosaic: return .mosaic(rect: box(from: start, to: end, square: false), block: mosaicBlock(strength))
        case .blur: return .blur(rect: box(from: start, to: end, square: false), radius: blurRadius(strength))
        default: return nil
        }
    }

    /// A freehand stroke with the pen or the highlighter, or `nil` for other tools or a dot.
    public static func strokeShape(_ tool: AnnotationTool, points: [AnnotationPoint]) -> AnnotationShapeKind? {
        let kept = simplified(points)
        // A click (every point in one place) draws nothing.
        guard kept.count >= 2, kept.contains(where: { $0 != kept[0] }) else { return nil }
        switch tool {
        case .pen: return .pen(points: kept)
        case .highlighter: return .highlighter(points: kept)
        default: return nil
        }
    }

    /// Mosaic block size (points) for a strength (the line width setting).
    public static func mosaicBlock(_ strength: Float) -> UInt32 {
        UInt32((strength * 3).rounded().clamped(to: 4...64))
    }

    /// Blur radius (points) for a strength.
    public static func blurRadius(_ strength: Float) -> Float {
        (strength * 2.5).clamped(to: 2...50)
    }

    /// The crop box a drag makes, kept inside the image; `nil` when it is too small.
    public static func cropBox(from start: AnnotationPoint, to end: AnnotationPoint, imageWidth: UInt32,
                               imageHeight: UInt32) -> AnnotationRect? {
        let rect = box(from: start, to: end, square: false)
        let left = max(rect.x, 0)
        let top = max(rect.y, 0)
        let right = min(rect.x + rect.width, Float(imageWidth))
        let bottom = min(rect.y + rect.height, Float(imageHeight))
        guard right - left >= minimumDrag, bottom - top >= minimumDrag else { return nil }
        return AnnotationRect(x: left, y: top, width: right - left, height: bottom - top)
    }

    static func distance(_ a: AnnotationPoint, _ b: AnnotationPoint) -> Float {
        let dx = a.x - b.x
        let dy = a.y - b.y
        return (dx * dx + dy * dy).squareRoot()
    }
}
