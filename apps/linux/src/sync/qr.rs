//! The pairing QR code as pixels. The `qr_text` holds the pairing secret, so the code is drawn
//! only in the pairing window and the pixels are dropped with it.

use qrcode::{Color, EcLevel, QrCode};

/// Modules of white border around the code, as the standard asks.
pub const QUIET_ZONE: usize = 4;
/// Bytes of one RGB pixel.
const RGB: usize = 3;
/// A dark channel value.
const DARK: u8 = 0x00;
/// A light channel value.
const LIGHT: u8 = 0xFF;

/// The modules of a QR code: `size` × `size`, dark or light.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Modules {
    size: usize,
    dark: Vec<bool>,
}

impl Modules {
    /// The code for `text` (error correction M), or `None` when it does not fit in a QR code.
    #[must_use]
    pub fn encode(text: &str) -> Option<Self> {
        let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M).ok()?;
        let size = code.width();
        let dark = code
            .to_colors()
            .into_iter()
            .map(|color| color == Color::Dark)
            .collect();
        Some(Self { size, dark })
    }

    /// Modules per side, without the quiet zone.
    #[must_use]
    pub fn size(&self) -> usize {
        self.size
    }

    /// Whether the module at column `x`, row `y` is dark (outside the code is light).
    #[must_use]
    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        x < self.size && y < self.size && self.dark.get(y * self.size + x) == Some(&true)
    }

    /// The largest whole pixels per module that fit the code with its quiet zone in `side`
    /// pixels (at least one).
    #[must_use]
    pub fn scale_for(&self, side: usize) -> usize {
        (side / (self.size + 2 * QUIET_ZONE)).max(1)
    }

    /// The code with its quiet zone as square rows of RGB pixels (three bytes each, no padding),
    /// `scale` pixels per module; returns the side in pixels and the bytes, top row first.
    #[must_use]
    pub fn rgb(&self, scale: usize) -> (usize, Vec<u8>) {
        let scale = scale.max(1);
        let modules = self.size + 2 * QUIET_ZONE;
        let side = modules * scale;
        let mut bytes = Vec::with_capacity(side * side * RGB);
        for row in 0..side {
            let y = (row / scale).wrapping_sub(QUIET_ZONE);
            for column in 0..side {
                let x = (column / scale).wrapping_sub(QUIET_ZONE);
                let value = if self.is_dark(x, y) { DARK } else { LIGHT };
                bytes.extend_from_slice(&[value; RGB]);
            }
        }
        (side, bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEMO: &str = "supercy-pair:1?a=192.0.2.10&p=40000&f=1A2B&w=demo&s=demo";

    #[test]
    fn a_pairing_text_becomes_a_square_code() {
        let Some(code) = Modules::encode(DEMO) else {
            unreachable!("the demo text fits");
        };
        let size = code.size();
        assert!(
            size >= 21 && (size - 21).is_multiple_of(4),
            "a QR version size"
        );
        // The finder pattern's corner modules are dark, the separator next to it light.
        assert!(code.is_dark(0, 0) && code.is_dark(size - 1, 0) && code.is_dark(0, size - 1));
        assert!(!code.is_dark(7, 0));
        assert!(!code.is_dark(size, 0) && !code.is_dark(0, usize::MAX));
    }

    #[test]
    fn pixels_have_a_quiet_zone_and_scale() {
        let Some(code) = Modules::encode("demo") else {
            unreachable!("short text fits");
        };
        let scale = code.scale_for(300);
        assert!(scale >= 1 && (code.size() + 2 * QUIET_ZONE) * scale <= 300);
        assert_eq!(code.scale_for(1), 1);
        let (side, bytes) = code.rgb(2);
        assert_eq!(side, (code.size() + 2 * QUIET_ZONE) * 2);
        assert_eq!(bytes.len(), side * side * RGB);
        assert_eq!(bytes[..RGB], [LIGHT; RGB], "the quiet zone is light");
        let first_module = (QUIET_ZONE * 2 * side + QUIET_ZONE * 2) * RGB;
        assert_eq!(
            bytes[first_module..first_module + RGB],
            [DARK; RGB],
            "the finder pattern starts dark"
        );
        assert_eq!(
            bytes[first_module + RGB..first_module + 2 * RGB],
            [DARK; RGB],
            "two pixels per module"
        );
        assert_eq!(code.rgb(0).0, code.size() + 2 * QUIET_ZONE);
    }

    #[test]
    fn text_too_long_for_a_qr_code_gives_none() {
        assert_eq!(Modules::encode(&"x".repeat(5_000)), None);
    }
}
