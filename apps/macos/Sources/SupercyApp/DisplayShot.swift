import AppKit
import ScreenCaptureKit

/// One display, frozen at the moment the screenshot started.
struct DisplayShot {
    let screen: NSScreen
    let displayID: CGDirectDisplayID
    /// The whole display, in pixels.
    let image: CGImage
    /// Image pixels per point.
    let scale: CGFloat
    /// Selectable windows on this display, front to back, in display space.
    let windows: [CaptureWindow]

    /// The display's own rectangle in display space.
    var bounds: CGRect { CGRect(origin: .zero, size: screen.frame.size) }
}
