import CoreGraphics
import Foundation

/// A window on screen that the overlay can highlight and select.
public struct CaptureWindow: Equatable {
    /// The window server's window number.
    public let id: UInt32
    /// The window's frame in display space (may extend past the display).
    public let frame: CGRect
    /// The process that owns the window, to ask it for the interface element under the pointer.
    public let pid: Int32

    public init(id: UInt32, frame: CGRect, pid: Int32 = 0) {
        self.id = id
        self.frame = frame
        self.pid = pid
    }

    /// Windows smaller than this (points, either side) are not offered for selection.
    public static let minimumSide: CGFloat = 40

    /// The windows of the window server's on-screen list (`CGWindowListCopyWindowInfo`, front
    /// to back) that can be selected on a display whose global bounds (top-left origin, as in
    /// that list) are `displayBounds`: normal windows of other processes, visible, not tiny,
    /// at least partly on the display. Frames are returned in display space, front to back.
    public static func selectable(from list: [[String: Any]], ownProcess: Int32, displayBounds: CGRect) -> [CaptureWindow] {
        list.compactMap { info -> CaptureWindow? in
            guard let number = (info["kCGWindowNumber"] as? NSNumber)?.uint32Value,
                  (info["kCGWindowLayer"] as? NSNumber)?.intValue == 0,
                  (info["kCGWindowOwnerPID"] as? NSNumber)?.int32Value != ownProcess,
                  ((info["kCGWindowAlpha"] as? NSNumber)?.doubleValue ?? 1) > 0,
                  let bounds = info["kCGWindowBounds"] as? [String: Any],
                  let frame = rect(from: bounds),
                  frame.width >= minimumSide, frame.height >= minimumSide,
                  frame.intersects(displayBounds)
            else { return nil }
            let pid = (info["kCGWindowOwnerPID"] as? NSNumber)?.int32Value ?? 0
            return CaptureWindow(id: number, frame: frame.offsetBy(dx: -displayBounds.minX, dy: -displayBounds.minY),
                                 pid: pid)
        }
    }

    /// The front-most window under `point` (display space).
    public static func window(at point: CGPoint, in windows: [CaptureWindow]) -> CaptureWindow? {
        windows.first { $0.frame.contains(point) }
    }

    /// Interface elements smaller than this (points, either side) are not offered.
    public static let minimumElementSide: CGFloat = 8

    /// The interface element to offer under the pointer (FR-10.3): `element` (display space) when
    /// it lies in `window`, is not tiny, and is clearly smaller than the window (else the window
    /// itself is the better choice).
    public static func element(_ element: CGRect?, in window: CaptureWindow?) -> CGRect? {
        guard let element, let window, element.width >= minimumElementSide, element.height >= minimumElementSide,
              window.frame.insetBy(dx: -1, dy: -1).contains(element) else { return nil }
        let share = (element.width * element.height) / max(window.frame.width * window.frame.height, 1)
        return share < 0.9 ? element : nil
    }

    private static func rect(from bounds: [String: Any]) -> CGRect? {
        guard let x = (bounds["X"] as? NSNumber)?.doubleValue, let y = (bounds["Y"] as? NSNumber)?.doubleValue,
              let width = (bounds["Width"] as? NSNumber)?.doubleValue,
              let height = (bounds["Height"] as? NSNumber)?.doubleValue else { return nil }
        return CGRect(x: x, y: y, width: width, height: height)
    }
}
