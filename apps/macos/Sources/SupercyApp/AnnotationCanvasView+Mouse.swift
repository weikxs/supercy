import AppKit

/// Mouse gestures: drawing, selecting, moving and resizing shapes.
extension AnnotationCanvasView {
    // MARK: Mouse

    override func resetCursorRects() {
        addCursorRect(viewport.imageRect, cursor: tool == .select ? .arrow : (tool == .text ? .iBeam : .crosshair))
    }

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        let point = viewport.imagePoint(convert(event.locationInWindow, from: nil))
        if textEditor != nil {
            finishTextEditing()
            if tool == .text { return }
        }
        switch tool {
        case .select: selectDown(at: point, event: event)
        case .pen, .highlighter, .eraser: gesture = .stroke(points: [point])
        case .text: beginText(at: point, editing: document.hitTest(point: point).flatMap(textShape))
        case .step:
            apply(.add(kind: .step(center: point, number: document.nextStepNumber()), style: palette.style))
        default:
            gesture = .drag(start: point, current: point, constrain: event.modifierFlags.contains(.shift))
        }
        needsDisplay = true
    }

    func selectDown(at point: AnnotationPoint, event: NSEvent) {
        let tolerance = Float(Self.handleSide) * pixelsPerPoint
        if selection.count == 1, let shape = document.shape(id: selection[0]),
           let handle = AnnotationHandles.handle(at: point, of: shape.kind, tolerance: tolerance) {
            gesture = .resize(id: shape.id, handle: handle, current: point)
            return
        }
        guard let hit = document.hitTest(point: point) else {
            if !event.modifierFlags.contains(.shift) { setSelection([]) }
            gesture = .band(start: point, current: point)
            return
        }
        if event.clickCount == 2, let text = textShape(hit) {
            beginText(at: point, editing: text)
            return
        }
        if event.modifierFlags.contains(.shift) {
            setSelection(selection.contains(hit) ? selection.filter { $0 != hit } : selection + [hit])
        } else if !selection.contains(hit) {
            setSelection([hit])
        }
        gesture = .move(start: point, current: point)
    }

    override func mouseDragged(with event: NSEvent) {
        let point = viewport.imagePoint(convert(event.locationInWindow, from: nil))
        let constrain = event.modifierFlags.contains(.shift)
        let before = gestureArea()
        switch gesture {
        case let .drag(start, _, _)?: gesture = .drag(start: start, current: point, constrain: constrain)
        case let .stroke(points)?: gesture = .stroke(points: points + [point])
        case let .move(start, _)?: gesture = .move(start: start, current: point)
        case let .resize(id, handle, _)?: gesture = .resize(id: id, handle: handle, current: point)
        case let .band(start, _)?: gesture = .band(start: start, current: point)
        case .none: return
        }
        redrawGesture(from: before)
    }

    override func mouseUp(with event: NSEvent) {
        let ended = gesture
        gesture = nil
        defer { needsDisplay = true }
        switch ended {
        case let .drag(start, current, constrain)?:
            if tool == .crop {
                if let box = AnnotationGesture.cropBox(from: start, to: current, imageWidth: document.imageWidth(),
                                                       imageHeight: document.imageHeight()) {
                    apply(.crop(rect: box))
                }
            } else if let kind = AnnotationGesture.dragShape(tool, from: start, to: current, constrain: constrain,
                                                             strength: palette.width) {
                apply(.add(kind: kind, style: palette.style))
            }
        case let .stroke(points)?:
            if tool == .eraser {
                apply(.erase(path: AnnotationGesture.simplified(points), radius: Self.eraserRadius))
            } else if let kind = AnnotationGesture.strokeShape(tool, points: points) {
                apply(.add(kind: kind, style: palette.style))
            }
        case let .move(start, current)?:
            let dx = current.x - start.x, dy = current.y - start.y
            if !selection.isEmpty, dx != 0 || dy != 0 { apply(.move(ids: selection, dx: dx, dy: dy)) }
        case let .resize(id, handle, current)?:
            apply(.resize(id: id, handle: handle, to: current))
        case let .band(start, current)?:
            let area = AnnotationGesture.box(from: start, to: current, square: false)
            if area.width > 0 || area.height > 0 {
                let found = document.shapesIn(area: area)
                setSelection(event.modifierFlags.contains(.shift) ? Array(Set(selection + found)) : found)
            }
        case .none:
            break
        }
    }
}
