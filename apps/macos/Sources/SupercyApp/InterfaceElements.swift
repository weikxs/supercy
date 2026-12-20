import AppKit
import ApplicationServices

/// The interface element (a button, a field, a list) under the pointer, asked of the app that
/// owns the window there through the Accessibility API (FR-10.3). Only when Supercy may use it
/// already (for pasting); it never asks for the permission here.
enum InterfaceElements {
    /// How long an app may take to answer before the window is offered instead.
    private static let timeout: Float = 0.05

    /// The element's frame in display space at `point` (display space) in `window`, on the
    /// display `display`; `nil` when there is none or the app does not answer.
    static func frame(at point: CGPoint, in window: CaptureWindow?, display: CGDirectDisplayID) -> CGRect? {
        guard let window, window.pid > 0, AXIsProcessTrusted() else { return nil }
        let origin = CGDisplayBounds(display).origin
        let app = AXUIElementCreateApplication(window.pid)
        AXUIElementSetMessagingTimeout(app, timeout)
        var hit: AXUIElement?
        guard AXUIElementCopyElementAtPosition(app, Float(point.x + origin.x), Float(point.y + origin.y), &hit) == .success,
              let element = hit,
              let position = axPosition(of: element), let size = axSize(of: element)
        else { return nil }
        return CGRect(origin: CGPoint(x: position.x - origin.x, y: position.y - origin.y), size: size)
    }

    private static func axPosition(of element: AXUIElement) -> CGPoint? {
        guard let value = axValue(of: element, kAXPositionAttribute) else { return nil }
        var point = CGPoint.zero
        return AXValueGetValue(value, .cgPoint, &point) ? point : nil
    }

    private static func axSize(of element: AXUIElement) -> CGSize? {
        guard let value = axValue(of: element, kAXSizeAttribute) else { return nil }
        var size = CGSize.zero
        return AXValueGetValue(value, .cgSize, &size) ? size : nil
    }

    private static func axValue(of element: AXUIElement, _ attribute: String) -> AXValue? {
        var raw: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, attribute as CFString, &raw) == .success, let raw,
              CFGetTypeID(raw) == AXValueGetTypeID() else { return nil }
        // The type was checked above: this is an AXValue.
        return unsafeBitCast(raw, to: AXValue.self)
    }
}
