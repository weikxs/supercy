import Foundation

/// What happened when the user chose an item.
public enum ChooseResult: Equatable {
    /// Copied and pasted into the front app.
    case pasted
    /// Copied only (the setting says so).
    case copied
    /// Copied, but pasting needs the Accessibility permission.
    case needsAccessibility
    /// The item could not be read.
    case failed(String)
}
