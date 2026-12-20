import Foundation

/// The desktop icons are windows of Finder at the desktop icon level; a screenshot can leave
/// them out (FR-10.12).
public enum DesktopIcons {
    /// Finder's bundle identifier.
    public static let finder = "com.apple.finder"

    /// Whether a window of the app `bundleID` at `layer` shows desktop icons, given the window
    /// level desktop icons use (`CGWindowLevelForKey(.desktopIconWindow)`).
    public static func isIconWindow(bundleID: String?, layer: Int, iconLayer: Int) -> Bool {
        bundleID == finder && layer == iconLayer
    }
}
