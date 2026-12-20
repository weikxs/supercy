import CoreImage
import Foundation

/// QR codes for the pairing window, drawn with Core Image's generator.
public enum QRCode {
    /// The QR code of `text` with sharp modules, at least `minimumSide` pixels wide; `nil` when
    /// Core Image cannot make one.
    public static func image(for text: String, minimumSide: Int = 200) -> CGImage? {
        guard let filter = CIFilter(name: "CIQRCodeGenerator") else { return nil }
        filter.setValue(Data(text.utf8), forKey: "inputMessage")
        filter.setValue("M", forKey: "inputCorrectionLevel")
        guard let code = filter.outputImage, code.extent.width > 0 else { return nil }
        let scale = (CGFloat(minimumSide) / code.extent.width).rounded(.up)
        let scaled = code.samplingNearest().transformed(by: CGAffineTransform(scaleX: scale, y: scale))
        return CIContext(options: [.useSoftwareRenderer: true]).createCGImage(scaled, from: scaled.extent)
    }
}
