import CoreGraphics
import Foundation
import ImageIO
import Vision

/// Reads the text in an image on this Mac with Apple's Vision framework, for Copy Text
/// (FR-14). Nothing leaves the Mac; the result is plain text, one recognized line per line.
public enum TextRecognizer {
    /// Languages Vision tries, best first: Simplified and Traditional Chinese, then English.
    static let preferredLanguages = ["zh-Hans", "zh-Hant", "en-US"]

    /// The text in `image`, in Vision's reading order; empty when there is none, `nil` when
    /// recognition failed. Takes a moment on a large image: call it off the main thread.
    public static func text(in image: CGImage) -> String? {
        let request = VNRecognizeTextRequest()
        request.recognitionLevel = .accurate
        request.usesLanguageCorrection = true
        let supported = (try? request.supportedRecognitionLanguages()) ?? []
        request.recognitionLanguages = preferredLanguages.filter(supported.contains)
        do {
            try VNImageRequestHandler(cgImage: image, options: [:]).perform([request])
        } catch {
            return nil
        }
        let lines = (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }
        return joined(lines)
    }

    /// The text in an encoded image (PNG, JPEG, TIFF…); `nil` when it cannot be decoded or read.
    public static func text(inImageData data: Data) -> String? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let image = CGImageSourceCreateImageAtIndex(source, 0, nil) else { return nil }
        return text(in: image)
    }

    /// Recognized lines as one text: trimmed, empty lines left out.
    static func joined(_ lines: [String]) -> String {
        lines.map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }.joined(separator: "\n")
    }

    /// Recognizes off the main thread and calls back on it with the text (`nil` when it failed).
    public static func recognize(_ image: CGImage, completion: @escaping (String?) -> Void) {
        DispatchQueue.global(qos: .userInitiated).async {
            let found = Self.text(in: image)
            DispatchQueue.main.async { completion(found) }
        }
    }

    /// Like `recognize(_:completion:)` for an encoded image.
    public static func recognize(imageData: Data, completion: @escaping (String?) -> Void) {
        DispatchQueue.global(qos: .userInitiated).async {
            let found = Self.text(inImageData: imageData)
            DispatchQueue.main.async { completion(found) }
        }
    }
}
