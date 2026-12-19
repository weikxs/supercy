import AppKit
import CoreText
import Foundation

/// Draws shapes with Core Graphics the way the core's renderer does (ADR-10), for the editor's
/// live preview. The context is in base-image pixels, y down. Mosaic and blur are not drawn
/// here: their pixels come from the core (`AnnotationDocument.renderRegion`).
public struct AnnotationPreview {
    let constants: AnnotationStyleConstants
    /// Pixels per point of the base image (style sizes are points).
    let scale: CGFloat
    let font: AnnotationFont?

    public init(constants: AnnotationStyleConstants, scale: Float, font: AnnotationFont?) {
        self.constants = constants
        self.scale = CGFloat(scale)
        self.font = font
    }

    public func draw(_ kind: AnnotationShapeKind, style: AnnotationStyle, in context: CGContext) {
        let width = CGFloat(style.strokeWidth) * scale
        let alpha = CGFloat(style.color.a) / 255 * CGFloat(style.opacity)
        context.saveGState()
        defer { context.restoreGState() }
        context.setLineCap(.round)
        context.setLineJoin(.round)
        context.setLineWidth(width)
        let color = style.color.cgColor(alpha: alpha)
        context.setStrokeColor(color)
        context.setFillColor(color)
        switch kind {
        case let .rect(rect, filled):
            let path = roundedRect(cgRect(rect), radius: CGFloat(constants.rectCornerRadiusPerWidth) * width)
            context.addPath(path)
            filled ? context.fillPath() : context.strokePath()
        case let .ellipse(rect, filled):
            context.addEllipse(in: cgRect(rect))
            filled ? context.fillPath() : context.strokePath()
        case let .line(from, to):
            context.addPath(Self.smoothPath([from, to]))
            context.strokePath()
        case let .arrow(from, to):
            drawArrow(from: from, to: to, style: style, alpha: alpha, in: context)
        case let .pen(points):
            stroke(points, width: width, in: context)
        case let .highlighter(points):
            context.setBlendMode(.multiply)
            let highlight = style.color.cgColor(alpha: alpha * CGFloat(constants.highlighterAlpha))
            context.setStrokeColor(highlight)
            context.setFillColor(highlight)
            stroke(points, width: width * CGFloat(constants.highlighterWidthFactor), in: context)
        case let .text(origin, text, fontSize):
            drawText(text, at: origin, size: CGFloat(fontSize) * scale, color: color, in: context)
        case let .step(center, number):
            drawStep(center: center, number: number, style: style, alpha: alpha, in: context)
        case .mosaic, .blur:
            break
        }
    }

    // MARK: Pieces

    private func stroke(_ points: [AnnotationPoint], width: CGFloat, in context: CGContext) {
        if points.count == 1, let dot = points.first {
            context.fillEllipse(in: CGRect(x: CGFloat(dot.x) - width / 2, y: CGFloat(dot.y) - width / 2,
                                           width: width, height: width))
            return
        }
        context.setLineWidth(width)
        context.addPath(Self.smoothPath(points))
        context.strokePath()
    }

    /// A polyline smoothed like the core's: quadratic curves through the midpoints.
    static func smoothPath(_ points: [AnnotationPoint]) -> CGPath {
        let path = CGMutablePath()
        guard let first = points.first else { return path }
        path.move(to: point(first))
        let rest = points.dropFirst()
        guard let last = rest.last else { return path }
        let middle = Array(rest.dropLast())
        for (index, control) in middle.enumerated() {
            let next = index + 1 < middle.count ? middle[index + 1] : last
            path.addQuadCurve(to: CGPoint(x: CGFloat(control.x + next.x) / 2, y: CGFloat(control.y + next.y) / 2),
                              control: point(control))
        }
        path.addLine(to: point(last))
        return path
    }

    private func roundedRect(_ rect: CGRect, radius wanted: CGFloat) -> CGPath {
        let radius = min(wanted, rect.width / 2, rect.height / 2)
        guard radius > 0 else { return CGPath(rect: rect, transform: nil) }
        let path = CGMutablePath()
        path.move(to: CGPoint(x: rect.minX + radius, y: rect.minY))
        path.addLine(to: CGPoint(x: rect.maxX - radius, y: rect.minY))
        path.addQuadCurve(to: CGPoint(x: rect.maxX, y: rect.minY + radius), control: CGPoint(x: rect.maxX, y: rect.minY))
        path.addLine(to: CGPoint(x: rect.maxX, y: rect.maxY - radius))
        path.addQuadCurve(to: CGPoint(x: rect.maxX - radius, y: rect.maxY), control: CGPoint(x: rect.maxX, y: rect.maxY))
        path.addLine(to: CGPoint(x: rect.minX + radius, y: rect.maxY))
        path.addQuadCurve(to: CGPoint(x: rect.minX, y: rect.maxY - radius), control: CGPoint(x: rect.minX, y: rect.maxY))
        path.addLine(to: CGPoint(x: rect.minX, y: rect.minY + radius))
        path.addQuadCurve(to: CGPoint(x: rect.minX + radius, y: rect.minY), control: CGPoint(x: rect.minX, y: rect.minY))
        path.closeSubpath()
        return path
    }

    private func drawArrow(from: AnnotationPoint, to: AnnotationPoint, style: AnnotationStyle, alpha: CGFloat,
                           in context: CGContext) {
        let dx = CGFloat(to.x - from.x)
        let dy = CGFloat(to.y - from.y)
        let length = (dx * dx + dy * dy).squareRoot()
        guard length > 0 else { return }
        let strokeWidth = CGFloat(style.strokeWidth)
        let headPoints = max(CGFloat(constants.arrowHeadLengthPerWidth) * strokeWidth, CGFloat(constants.arrowHeadMinLength))
        let head = min(headPoints * scale, length)
        let ux = dx / length
        let uy = dy / length
        let half = head * tan(CGFloat(constants.arrowHeadHalfAngleDegrees) * .pi / 180)
        let tip = point(to)
        let base = CGPoint(x: tip.x - ux * head, y: tip.y - uy * head)
        // One layer, so the shaft and head overlap without doubling a translucent colour.
        context.setAlpha(alpha)
        context.beginTransparencyLayer(auxiliaryInfo: nil)
        let solid = style.color.cgColor(alpha: 1)
        context.setStrokeColor(solid)
        context.setFillColor(solid)
        context.move(to: point(from))
        context.addLine(to: base)
        context.strokePath()
        context.move(to: tip)
        context.addLine(to: CGPoint(x: base.x - uy * half, y: base.y + ux * half))
        context.addLine(to: CGPoint(x: base.x + uy * half, y: base.y - ux * half))
        context.closePath()
        context.fillPath()
        context.endTransparencyLayer()
    }

    private func drawStep(center: AnnotationPoint, number: UInt32, style: AnnotationStyle, alpha: CGFloat,
                          in context: CGContext) {
        let radius = (CGFloat(constants.stepBaseRadius) + CGFloat(constants.stepRadiusPerWidth)
            * CGFloat(style.strokeWidth)) * scale
        let middle = point(center)
        context.fillEllipse(in: CGRect(x: middle.x - radius, y: middle.y - radius, width: radius * 2, height: radius * 2))
        guard let digits = line(String(number), size: radius * CGFloat(constants.stepFontSizePerRadius),
                                color: AnnotationColor(r: 255, g: 255, b: 255, a: 255).cgColor(alpha: alpha))
        else { return }
        let bounds = CTLineGetImageBounds(digits, context)
        // y is down in the context: draw the glyphs upright, centred on the circle.
        context.saveGState()
        context.translateBy(x: middle.x - bounds.midX, y: middle.y + bounds.midY)
        context.scaleBy(x: 1, y: -1)
        context.textPosition = .zero
        CTLineDraw(digits, context)
        context.restoreGState()
    }

    private func drawText(_ text: String, at origin: AnnotationPoint, size: CGFloat, color: CGColor,
                          in context: CGContext) {
        guard let font else { return }
        let ctFont = font.ctFont(size: size)
        let ascent = CTFontGetAscent(ctFont)
        let lineHeight = CGFloat(constants.textLineHeight) * size
        for (index, part) in text.components(separatedBy: "\n").enumerated() {
            guard let typeset = line(part, size: size, color: color) else { continue }
            context.saveGState()
            context.translateBy(x: CGFloat(origin.x), y: CGFloat(origin.y) + ascent + CGFloat(index) * lineHeight)
            context.scaleBy(x: 1, y: -1)
            context.textPosition = .zero
            CTLineDraw(typeset, context)
            context.restoreGState()
        }
    }

    private func line(_ text: String, size: CGFloat, color: CGColor) -> CTLine? {
        guard let font, !text.isEmpty else { return nil }
        let attributes: [NSAttributedString.Key: Any] = [
            NSAttributedString.Key(kCTFontAttributeName as String): font.ctFont(size: size),
            NSAttributedString.Key(kCTForegroundColorAttributeName as String): color,
        ]
        return CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: attributes))
    }

    // MARK: Conversions

    private static func point(_ p: AnnotationPoint) -> CGPoint { CGPoint(x: CGFloat(p.x), y: CGFloat(p.y)) }
    private func point(_ p: AnnotationPoint) -> CGPoint { Self.point(p) }
}

extension AnnotationColor {
    /// The colour with `alpha` (its own alpha channel is left out), for Core Graphics.
    public func cgColor(alpha: CGFloat) -> CGColor {
        CGColor(srgbRed: CGFloat(r) / 255, green: CGFloat(g) / 255, blue: CGFloat(b) / 255, alpha: alpha)
    }

    /// The colour, opaque, for AppKit.
    public var nsColor: NSColor {
        NSColor(srgbRed: CGFloat(r) / 255, green: CGFloat(g) / 255, blue: CGFloat(b) / 255, alpha: 1)
    }
}

/// Conversions between the core's rectangles and Core Graphics'.
public func cgRect(_ rect: AnnotationRect) -> CGRect {
    CGRect(x: CGFloat(rect.x), y: CGFloat(rect.y), width: CGFloat(rect.width), height: CGFloat(rect.height))
}

public func annotationRect(_ rect: CGRect) -> AnnotationRect {
    AnnotationRect(x: Float(rect.minX), y: Float(rect.minY), width: Float(rect.width), height: Float(rect.height))
}
