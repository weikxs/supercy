import CoreGraphics
import Foundation

/// The corners and edges of a selection that can be dragged to resize it, and its inside,
/// which moves it.
public enum SelectionHandle: CaseIterable, Equatable {
    case topLeft, top, topRight, right, bottomRight, bottom, bottomLeft, left, inside
}

/// An arrow key.
public enum NudgeDirection: Equatable {
    case left, right, up, down
}
