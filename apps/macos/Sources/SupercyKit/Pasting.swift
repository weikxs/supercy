import Foundation

/// Simulates ⌘V in the front app. Needs the Accessibility permission.
public protocol Pasting: AnyObject {
    /// Whether Supercy may send key events.
    var isTrusted: Bool { get }
    /// Asks the system for the permission (shows the system prompt).
    func requestTrust()
    /// Sends ⌘V to the front app.
    func paste()
}
