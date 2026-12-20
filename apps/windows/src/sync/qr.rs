//! The pairing QR code as pixels. The `qr_text` holds the pairing secret, so the code is drawn
//! only in the pairing window and the pixels are dropped with it.

use qrcode::{Color, EcLevel, QrCode};

/// Modules of white border around the code, as the standard asks.
pub const QUIET_ZONE: usize = 4;
/// A dark pixel (`0x00RRGGBB`).
pub const DARK: u32 = 0x0000_0000;
/// A light pixel.
pub const LIGHT: u32 = 0x00FF_FFFF;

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

    /// The code with its quiet zone as square rows of `0x00RRGGBB` pixels, `scale` pixels per
    /// module; returns the side in pixels and the pixels, top row first.
    #[must_use]
    pub fn pixels(&self, scale: usize) -> (usize, Vec<u32>) {
        let scale = scale.max(1);
        let modules = self.size + 2 * QUIET_ZONE;
        let side = modules * scale;
        let mut pixels = Vec::with_capacity(side * side);
        for row in 0..side {
            let y = (row / scale).wrapping_sub(QUIET_ZONE);
            for column in 0..side {
                let x = (column / scale).wrapping_sub(QUIET_ZONE);
                pixels.push(if self.is_dark(x, y) { DARK } else { LIGHT });
            }
        }
        (side, pixels)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEMO: &str = "supercy-pair:1?a=192.0.2.10&p=40000&f=1A2B&w=demo&s=demo";

    #[test]
    fn a_pairing_text_becomes_a_square_code() {
        let code = Modules::encode(DEMO);
        let Some(code) = code else {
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
        let (side, pixels) = code.pixels(2);
        assert_eq!(side, (code.size() + 2 * QUIET_ZONE) * 2);
        assert_eq!(pixels.len(), side * side);
        assert_eq!(pixels[0], LIGHT, "the quiet zone is light");
        let first_module = QUIET_ZONE * 2 * side + QUIET_ZONE * 2;
        assert_eq!(pixels[first_module], DARK, "the finder pattern starts dark");
        assert_eq!(pixels[first_module + 1], DARK, "two pixels per module");
        assert_eq!(code.pixels(0).0, code.size() + 2 * QUIET_ZONE);
    }

    #[test]
    fn text_too_long_for_a_qr_code_gives_none() {
        assert_eq!(Modules::encode(&"x".repeat(5_000)), None);
    }
}
