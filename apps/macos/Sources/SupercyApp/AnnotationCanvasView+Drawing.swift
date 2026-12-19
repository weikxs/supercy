import AppKit

/// Drawing the canvas: the base image, the shapes, the gesture under way and the handles.
extension AnnotationCanvasView {
    // MARK: Drawing

    override func draw(_ dirtyRect: NSRect) {
        guard let context = NSGraphicsContext.current?.cgContext else { return }
        NSColor.windowBackgroundColor.setFill()
        dirtyRect.fill()
        let port = viewport
        context.saveGState()
        context.translateBy(x: port.origin.x, y: port.origin.y)
        context.scaleBy(x: port.displayScale, y: port.displayScale)
        drawBase(under: dirtyRect, viewport: port, context: context)
        drawShapes(context)
        drawGesture(context)
        context.restoreGState()
        drawCrop(context, viewport: port)
        drawSelection(context, viewport: port)
    }

    /// Draws the part of the base image under `dirtyRect` (view points), a few pixels wider so the
    /// smoothing at its edges is the same as when the whole image is drawn.
    func drawBase(under dirtyRect: CGRect, viewport port: AnnotationViewport, context: CGContext) {
        let whole = CGRect(x: 0, y: 0, width: base.width, height: base.height)
        let under = CGRect(x: (dirtyRect.minX - port.origin.x) / port.displayScale,
                           y: (dirtyRect.minY - port.origin.y) / port.displayScale,
                           width: dirtyRect.width / port.displayScale, height: dirtyRect.height / port.displayScale)
        let part = under.insetBy(dx: -Self.baseOverdraw, dy: -Self.baseOverdraw).integral.intersection(whole)
        guard !part.isNull, !part.isEmpty else { return }
        if part == whole {
            drawImage(base, in: whole, context: context)
        } else if let pixels = base.cropping(to: part) {
            drawImage(pixels, in: part, context: context)
        }
    }

    /// Draws `image` upright into `rect` of the flipped context.
    func drawImage(_ image: CGImage, in rect: CGRect, context: CGContext) {
        context.saveGState()
        context.translateBy(x: rect.minX, y: rect.maxY)
        context.scaleBy(x: 1, y: -1)
        context.interpolationQuality = .high
        context.draw(image, in: CGRect(origin: .zero, size: rect.size))
        context.restoreGState()
    }

    func drawShapes(_ context: CGContext) {
        let moving: (dx: Float, dy: Float)? = {
            guard case let .move(start, current)? = gesture else { return nil }
            return (current.x - start.x, current.y - start.y)
        }()
        for shape in shapes {
            if shape.id == editingTextId { continue }
            let offset = selection.contains(shape.id) ? moving : nil
            context.saveGState()
            if let offset { context.translateBy(x: CGFloat(offset.dx), y: CGFloat(offset.dy)) }
            switch shape.kind {
            case let .mosaic(rect, _), let .blur(rect, _):
                if offset == nil, let pixels = effect(for: shape.id, rect: rect) {
                    drawImage(pixels.image, in: pixels.rect, context: context)
                } else {
                    drawEffectOutline(rect, context: context)
                }
            default:
                if case let .resize(id, handle, current)? = gesture, id == shape.id,
                   let resized = AnnotationGesture.resized(shape.kind, handle: handle, to: current) {
                    preview.draw(resized, style: shape.style, in: context)
                } else {
                    preview.draw(shape.kind, style: shape.style, in: context)
                }
            }
            context.restoreGState()
        }
    }

    /// The core's pixels for a mosaic or blur area (the composite there), cached until the next edit.
    func effect(for id: UInt64, rect: AnnotationRect) -> (image: CGImage, rect: CGRect)? {
        let clipped = cgRect(rect).integral.intersection(CGRect(x: 0, y: 0, width: base.width, height: base.height))
        guard !clipped.isEmpty else { return nil }
        if let cached = effects[id] { return (cached, clipped) }
        guard let region = try? document.renderRegion(region: annotationRect(clipped)),
              let image = Self.image(region) else { return nil }
        effects[id] = image
        return (image, CGRect(x: CGFloat(region.x), y: CGFloat(region.y), width: CGFloat(region.width),
                              height: CGFloat(region.height)))
    }

    static func image(_ region: RenderedRegion) -> CGImage? {
        guard let provider = CGDataProvider(data: region.rgba as CFData),
              let space = CGColorSpace(name: CGColorSpace.sRGB) else { return nil }
        return CGImage(width: Int(region.width), height: Int(region.height), bitsPerComponent: 8, bitsPerPixel: 32,
                       bytesPerRow: Int(region.width) * 4, space: space,
                       bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.last.rawValue), provider: provider,
                       decode: nil, shouldInterpolate: false, intent: .defaultIntent)
    }

    func drawEffectOutline(_ rect: AnnotationRect, context: CGContext) {
        context.setStrokeColor(NSColor.secondaryLabelColor.cgColor)
        context.setLineWidth(1 / viewport.displayScale)
        context.setLineDash(phase: 0, lengths: [4 / viewport.displayScale, 4 / viewport.displayScale])
        context.stroke(cgRect(rect))
    }

    func drawGesture(_ context: CGContext) {
        switch gesture {
        case let .drag(start, current, constrain)?:
            if tool == .crop {
                return
            }
            guard let kind = AnnotationGesture.dragShape(tool, from: start, to: current, constrain: constrain,
                                                         strength: palette.width) else { return }
            switch kind {
            case let .mosaic(rect, _), let .blur(rect, _): drawEffectOutline(rect, context: context)
            default: preview.draw(kind, style: palette.style, in: context)
            }
        case let .stroke(points)?:
            if tool == .eraser {
                context.setStrokeColor(NSColor.systemGray.withAlphaComponent(0.5).cgColor)
                context.setLineWidth(CGFloat(Self.eraserRadius * document.imageScale() * 2))
                context.setLineCap(.round)
                context.addPath(AnnotationPreview.smoothPath(points))
                context.strokePath()
            } else if let kind = AnnotationGesture.strokeShape(tool, points: points) {
                preview.draw(kind, style: palette.style, in: context)
            }
        default:
            break
        }
    }

    /// Dims what the crop box leaves out (or the box being dragged with the crop tool).
    func drawCrop(_ context: CGContext, viewport port: AnnotationViewport) {
        var box = document.crop()
        if case let .drag(start, current, _)? = gesture, tool == .crop {
            box = AnnotationGesture.cropBox(from: start, to: current, imageWidth: document.imageWidth(),
                                            imageHeight: document.imageHeight())
        }
        guard let box else { return }
        let kept = port.viewRect(box)
        context.saveGState()
        context.addRect(port.imageRect)
        context.addRect(kept)
        context.setFillColor(NSColor.black.withAlphaComponent(0.5).cgColor)
        context.fillPath(using: .evenOdd)
        context.setStrokeColor(NSColor.white.cgColor)
        context.setLineWidth(1)
        context.stroke(kept.insetBy(dx: 0.5, dy: 0.5))
        context.restoreGState()
    }

    func drawSelection(_ context: CGContext, viewport port: AnnotationViewport) {
        context.saveGState()
        defer { context.restoreGState() }
        context.setLineWidth(1)
        if case let .band(start, current)? = gesture {
            let rect = port.viewRect(AnnotationGesture.box(from: start, to: current, square: false))
            context.setFillColor(NSColor.controlAccentColor.withAlphaComponent(0.12).cgColor)
            context.fill(rect)
            context.setStrokeColor(NSColor.controlAccentColor.cgColor)
            context.stroke(rect)
        }
        guard !selection.isEmpty, case .none = gesture,
              let bounds = document.selectionBounds(shapeIds: selection) else { return }
        context.setStrokeColor(NSColor.controlAccentColor.cgColor)
        context.setLineDash(phase: 0, lengths: [4, 3])
        context.stroke(port.viewRect(bounds).insetBy(dx: -3, dy: -3))
        context.setLineDash(phase: 0, lengths: [])
        guard selection.count == 1, let shape = document.shape(id: selection[0]) else { return }
        for (_, point) in AnnotationHandles.handles(of: shape.kind) {
            let center = port.viewPoint(point)
            let side = Self.handleSide
            let square = CGRect(x: center.x - side / 2, y: center.y - side / 2, width: side, height: side)
            context.setFillColor(NSColor.white.cgColor)
            context.fill(square)
            context.setStrokeColor(NSColor.controlAccentColor.cgColor)
            context.stroke(square)
        }
    }
}
