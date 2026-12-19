import Foundation

/// The editor's tools (FR-11), each with a one-letter key (06-capture-macos §2).
public enum AnnotationTool: String, CaseIterable {
    case select, rect, ellipse, line, arrow, pen, highlighter, text, step, mosaic, blur, eraser, crop

    /// The key that picks the tool, without modifiers.
    public var key: String {
        switch self {
        case .select: return "v"
        case .rect: return "r"
        case .ellipse: return "o"
        case .line: return "l"
        case .arrow: return "a"
        case .pen: return "p"
        case .highlighter: return "h"
        case .text: return "t"
        case .step: return "n"
        case .mosaic: return "m"
        case .blur: return "b"
        case .eraser: return "e"
        case .crop: return "c"
        }
    }

    /// The SF Symbol of its toolbar button.
    public var symbolName: String {
        switch self {
        case .select: return "cursorarrow"
        case .rect: return "rectangle"
        case .ellipse: return "circle"
        case .line: return "line.diagonal"
        case .arrow: return "arrow.up.right"
        case .pen: return "scribble"
        case .highlighter: return "highlighter"
        case .text: return "textformat"
        case .step: return "1.circle"
        case .mosaic: return "checkerboard.rectangle"
        case .blur: return "drop"
        case .eraser: return "eraser"
        case .crop: return "crop"
        }
    }

    /// Its name in the interface.
    public var titleKey: L10nKey {
        switch self {
        case .select: return .toolSelect
        case .rect: return .toolRectangle
        case .ellipse: return .toolEllipse
        case .line: return .toolLine
        case .arrow: return .toolArrow
        case .pen: return .toolPen
        case .highlighter: return .toolHighlighter
        case .text: return .toolText
        case .step: return .toolStep
        case .mosaic: return .toolMosaic
        case .blur: return .toolBlur
        case .eraser: return .toolEraser
        case .crop: return .toolCrop
        }
    }

    /// The tool for a key typed without modifiers.
    public static func tool(forKey key: String) -> AnnotationTool? {
        allCases.first { $0.key == key.lowercased() }
    }

    /// Whether the tool draws by dragging out a box or a line (as opposed to a click or a path).
    var dragsOutShape: Bool {
        switch self {
        case .rect, .ellipse, .line, .arrow, .mosaic, .blur, .crop: return true
        default: return false
        }
    }
}
