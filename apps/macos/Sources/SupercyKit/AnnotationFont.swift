import CoreText
import Foundation

/// The system font the editor hands to the core for text and step numbers (D-7: the core ships
/// none). It has to cover Chinese as well as Latin text, because the core has no fallback
/// fonts; the live preview draws with the same face so it matches the export.
public struct AnnotationFont {
    /// Single-face fonts that cover Chinese and Latin, best first.
    static let candidates = ["ArialUnicodeMS", "HiraginoSansGB-W3", "STHeitiSC-Light"]

    /// The font file's bytes.
    public let data: Data
    /// The face in a collection (0 for a single font file).
    public let index: UInt32
    /// The PostScript name, for drawing the preview with Core Text.
    public let postScriptName: String

    /// The first candidate this Mac has, read from its file; `nil` when none is usable.
    public static func load() -> AnnotationFont? {
        for name in candidates {
            if let font = load(postScriptName: name) { return font }
        }
        return nil
    }

    static func load(postScriptName name: String) -> AnnotationFont? {
        let font = CTFontCreateWithName(name as CFString, 12, nil)
        guard (CTFontCopyPostScriptName(font) as String) == name,
              let url = CTFontCopyAttribute(font, kCTFontURLAttribute) as? URL,
              let data = try? Data(contentsOf: url, options: .mappedIfSafe) else { return nil }
        guard let index = faceIndex(of: name, in: url) else { return nil }
        return AnnotationFont(data: data, index: index, postScriptName: name)
    }

    /// Which face of the file at `url` is `name` (always 0 for a file with one face).
    static func faceIndex(of name: String, in url: URL) -> UInt32? {
        guard let descriptors = CTFontManagerCreateFontDescriptorsFromURL(url as CFURL) as? [CTFontDescriptor] else {
            return nil
        }
        let names = descriptors.map { CTFontDescriptorCopyAttribute($0, kCTFontNameAttribute) as? String }
        return names.firstIndex(of: name).map { UInt32($0) }
    }

    /// A Core Text font of this face at `size` points, for the preview.
    public func ctFont(size: CGFloat) -> CTFont {
        CTFontCreateWithName(postScriptName as CFString, size, nil)
    }
}
