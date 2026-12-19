import AppKit

/// Keys on the canvas: tools, deleting and nudging the selection.
extension AnnotationCanvasView {
    // MARK: Keys

    override func keyDown(with event: NSEvent) {
        let flags = event.modifierFlags.intersection(.shortcutRelevant)
        switch (event.keyCode, flags) {
        case (KeyCode.delete, []), (KeyCode.forwardDelete, []): deleteSelection()
        case (KeyCode.left, _), (KeyCode.right, _), (KeyCode.down, _), (KeyCode.up, _):
            nudgeSelection(event.keyCode, large: flags.contains(.shift))
        default:
            if flags.isEmpty, let key = event.charactersIgnoringModifiers,
               let picked = AnnotationTool.tool(forKey: key) {
                tool = picked
                delegate?.canvasSelectionDidChange(self)
            } else {
                super.keyDown(with: event)
            }
        }
    }

    func nudgeSelection(_ keyCode: UInt16, large: Bool) {
        guard !selection.isEmpty else { return }
        let step = large ? Self.largeNudge : Self.nudge
        let delta: (dx: Float, dy: Float)
        switch keyCode {
        case KeyCode.left: delta = (-step, 0)
        case KeyCode.right: delta = (step, 0)
        case KeyCode.down: delta = (0, step)
        default: delta = (0, -step)
        }
        apply(.move(ids: selection, dx: delta.dx, dy: delta.dy))
    }
}
