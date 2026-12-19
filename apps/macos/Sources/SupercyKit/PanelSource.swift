import Foundation

/// What the history panel lists: the history, or one snippet group.
public enum PanelSource: Equatable {
    case history
    case group(String)
}
