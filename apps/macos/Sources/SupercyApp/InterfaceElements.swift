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
              let position: CGPoint = value(of: element, kAXPositionAttribute, as: .cgPoint, zero: .zero),
              let size: CGSize = value(of: element, kAXSizeAttribute, as: .cgSize, zero: .zero)
        else { return nil }
        return CGRect(origin: CGPoint(x: position.x - origin.x, y: position.y - origin.y), size: size)
    }

    private static func value<T>(of element: AXUIElement, _ attribute: String, as type: AXValueType, zero: T) -> T? {
        var raw: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, attribute as CFString, &raw) == .success, let raw,
              CFGetTypeID(raw) == AXValueGetTypeID() else { return nil }
        var result = zero
        // The type was checked above: this is an AXValue.
        let axValue = unsafeBitCast(raw, to: AXValue.self)
        return AXValueGetValue(axValue, type, &result) ? result : nil
    }
}
