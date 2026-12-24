//! Export: composite, crop, encode (PNG or JPEG).

use crate::AnnotateError;
use crate::document::Document;
use crate::render::{Rendered, render};
use crate::text::Font;

/// The encoded format of an export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    /// PNG, lossless; keeps transparency.
    Png,
    /// JPEG with `quality` from 1 to 100; transparent areas become white.
    Jpeg {
        /// Quality, 1 (smallest) to 100 (best).
        quality: u8,
    },
}

impl ExportFormat {
    /// The file extension, without the dot.
    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg { .. } => "jpg",
        }
    }
}

/// Composites `document`, crops it to its crop box and encodes it.
///
/// # Errors
///
/// [`AnnotateError::InvalidQuality`] for a JPEG quality outside 1–100;
/// [`AnnotateError::Encode`] when encoding fails.
pub fn export(
    document: &Document,
    font: Option<&Font>,
    format: ExportFormat,
) -> Result<Vec<u8>, AnnotateError> {
    if let ExportFormat::Jpeg { quality } = format
        && !(1..=100).contains(&quality)
    {
        return Err(AnnotateError::InvalidQuality);
    }
    let rendered = render(document, font)?;
    match format {
        ExportFormat::Png => encode_png(&rendered),
        ExportFormat::Jpeg { quality } => encode_jpeg(&rendered, quality),
    }
}

/// Encodes as PNG: RGB when every pixel is opaque (smaller), RGBA otherwise. Uses the fast
/// compression level: screenshots compress well, and export must stay under a second.
///
/// # Errors
///
/// [`AnnotateError::Encode`] when the encoder fails.
pub fn encode_png(rendered: &Rendered) -> Result<Vec<u8>, AnnotateError> {
    let (color, data) = if rendered.is_opaque() {
        (png::ColorType::Rgb, rendered.to_rgb_on_white())
    } else {
        (png::ColorType::Rgba, rendered.to_rgba())
    };
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, rendered.width(), rendered.height());
    encoder.set_color(color);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().map_err(|_| AnnotateError::Encode)?;
    writer
        .write_image_data(&data)
        .map_err(|_| AnnotateError::Encode)?;
    writer.finish().map_err(|_| AnnotateError::Encode)?;
    Ok(out)
}

/// Encodes as JPEG over a white background.
///
/// # Errors
///
/// [`AnnotateError::InvalidQuality`] outside 1–100; [`AnnotateError::Encode`] for images wider or
/// taller than 65535 pixels.
pub fn encode_jpeg(rendered: &Rendered, quality: u8) -> Result<Vec<u8>, AnnotateError> {
    let width = u16::try_from(rendered.width()).map_err(|_| AnnotateError::Encode)?;
    let height = u16::try_from(rendered.height()).map_err(|_| AnnotateError::Encode)?;
    if !(1..=100).contains(&quality) {
        return Err(AnnotateError::InvalidQuality);
    }
    Ok(crate::jpeg::encode(
        &rendered.to_rgb_on_white(),
        width,
        height,
        quality,
    ))
}
