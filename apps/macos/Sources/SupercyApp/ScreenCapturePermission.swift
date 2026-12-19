import AppKit
import ScreenCaptureKit

/// The Screen Recording permission. Only checked when the user starts a screenshot (or looks
/// at the permissions tab); macOS is asked only when the user chooses to open the settings.
enum ScreenCapturePermission {
    static var isAllowed: Bool { CGPreflightScreenCaptureAccess() }

    /// Lets macOS list Supercy under Screen Recording (its own prompt, the first time), then
    /// opens that pane of System Settings.
    static func openSettings() {
        if !CGPreflightScreenCaptureAccess() { _ = CGRequestScreenCaptureAccess() }
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture") {
            NSWorkspace.shared.open(url)
        }
    }
}
