import CoreGraphics
import Foundation

/// How far a change on the editor canvas reaches, so a drag redraws only that part of the view
/// and an edit re-renders only the mosaic and blur areas it touches. Boxes are in base-image pixels.
extension AnnotationPreview {
    /// Extra pixels around a drawn box, for anti-aliasing.
    static let antialiasMargin: CGFloat = 2

    /// The box `kind` covers when drawn with `style`: its points plus half the stroke, the arrow
    /// head or the step circle; `nil` for text, whose size only the font can tell.
    public func drawnBox(_ kind: AnnotationShapeKind, style: AnnotationStyle) -> CGRect? {
        let half = CGFloat(style.strokeWidth) * scale / 2
        let reach: CGFloat
        let core: CGRect?
        switch kind {
        case let .rect(rect, _), let .ellipse(rect, _), let .mosaic(rect, _), let .blur(rect, _):
            core = cgRect(rect)
            reach = half
        case let .line(from, to):
            core = cgRect(AnnotationGesture.box(from: from, to: to, square: false))
            reach = half
        case let .arrow(from, to):
            core = cgRect(AnnotationGesture.box(from: from, to: to, square: false))
            let head = max(CGFloat(constants.arrowHeadLengthPerWidth) * CGFloat(style.strokeWidth),
                           CGFloat(constants.arrowHeadMinLength)) * scale
            reach = max(half, head)
        case .pen:
            core = AnnotationHandles.box(of: kind).map(cgRect)
            reach = half
        case .highlighter:
            core = AnnotationHandles.box(of: kind).map(cgRect)
            reach = half * CGFloat(constants.highlighterWidthFactor)
        case let .step(center, _):
            let radius = (CGFloat(constants.stepBaseRadius) + CGFloat(constants.stepRadiusPerWidth)
                * CGFloat(style.strokeWidth)) * scale
            core = CGRect(x: CGFloat(center.x), y: CGFloat(center.y), width: 0, height: 0)
            reach = radius
        case .text:
            return nil
        }
        return core?.insetBy(dx: -(reach + Self.antialiasMargin), dy: -(reach + Self.antialiasMargin))
    }
}

/// Which cached mosaic and blur pixels an edit makes stale. The core renders an effect from the
/// composite under it, and effects that overlap are rendered together, so an effect is stale when
/// a changed shape reaches it or reaches an effect that overlaps it.
public enum AnnotationEffects {
    /// Ids of the shapes added, removed or changed between `before` and `after`.
    public static func changedIds(before: [AnnotationShape], after: [AnnotationShape]) -> Set<UInt64> {
        let old = Dictionary(before.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        let new = Dictionary(after.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        return Set(old.keys).union(new.keys).filter { old[$0] != new[$0] }
    }

    /// The mosaic and blur areas of `shapes`, by id.
    public static func areas(of shapes: [AnnotationShape]) -> [UInt64: CGRect] {
        var areas: [UInt64: CGRect] = [:]
        for shape in shapes {
            switch shape.kind {
            case let .mosaic(rect, _), let .blur(rect, _): areas[shape.id] = cgRect(rect)
            default: continue
            }
        }
        return areas
    }

    /// Ids of the effects (in `before` or `after`) whose pixels the edit from `before` to `after`
    /// changes. `box` tells where a shape is drawn; when it cannot tell for a changed shape,
    /// every effect is stale.
    public static func stale(before: [AnnotationShape], after: [AnnotationShape],
                             box: (AnnotationShape) -> CGRect?) -> Set<UInt64> {
        let changed = changedIds(before: before, after: after)
        let oldAreas = areas(of: before)
        let newAreas = areas(of: after)
        let everyEffect = Set(oldAreas.keys).union(newAreas.keys)
        guard !changed.isEmpty else { return [] }
        var changedBoxes: [CGRect] = []
        for shape in before + after where changed.contains(shape.id) {
            guard let drawn = box(shape) else { return everyEffect }
            changedBoxes.append(drawn)
        }
        return reached(from: changedBoxes, effects: newAreas).union(changed.intersection(everyEffect))
    }

    /// The effects touching one of `boxes`, and those touching one of them, and so on.
    static func reached(from boxes: [CGRect], effects: [UInt64: CGRect]) -> Set<UInt64> {
        var dirty = boxes
        var found = Set<UInt64>()
        var grew = true
        while grew {
            grew = false
            for (id, area) in effects where !found.contains(id) && dirty.contains(where: { touches($0, area) }) {
                found.insert(id)
                dirty.append(area)
                grew = true
            }
        }
        return found
    }

    /// Whether two boxes overlap or share an edge (an empty box counts by its position).
    static func touches(_ a: CGRect, _ b: CGRect) -> Bool {
        a.minX <= b.maxX && b.minX <= a.maxX && a.minY <= b.maxY && b.minY <= a.maxY
    }
}
