//! The content of a received item (M4, T11, T17): what is refused, what is changed, and the
//! receiver's own rules that do not depend on the source app.

use cy_filter::{FilterPolicy, detect_sensitive};
use cy_model::{ImageFormat, PNG_SIGNATURE, Representation, SecretBytes, SecretString};

use crate::limits::{MAX_IMAGE_SIDE, MAX_REPS, MAX_SYNC_IMAGE_BYTES};
use crate::sanitize::{sanitize_html, sanitize_rtf};

/// Why received content is not kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ContentRejection {
    /// File references are never synced.
    #[error("file references are never synced")]
    FileRef,
    /// No representation at all.
    #[error("the item has no content")]
    Empty,
    /// More than [`MAX_REPS`] representations.
    #[error("the item has too many representations")]
    TooManyReps,
    /// An image that is neither PNG nor JPEG.
    #[error("only PNG and JPEG images are synced")]
    ImageFormat,
    /// An image whose bytes do not start like its format, or whose size cannot be read.
    #[error("the image does not match its format")]
    ImageSignature,
    /// An image wider or taller than [`MAX_IMAGE_SIDE`], or empty.
    #[error("the image is too wide or too tall")]
    ImageDimensions,
    /// An image larger than [`MAX_SYNC_IMAGE_BYTES`]: no device sends one.
    #[error("the image is larger than the sync limit")]
    ImageOverSyncLimit,
    /// An image larger than this device keeps.
    #[error("the image is larger than this device keeps")]
    ImageTooLarge,
    /// Text longer than this device keeps.
    #[error("the text is longer than this device keeps")]
    TextTooLarge,
    /// This kind of content (text or images) is switched off on this device.
    #[error("this kind of content is not recorded on this device")]
    KindDisabled,
    /// The content matches one of this device's ignore patterns.
    #[error("the content matches an ignore pattern")]
    IgnoredPattern,
    /// This device's detection finds the content sensitive.
    #[error("the content looks sensitive")]
    Sensitive,
}

impl ContentRejection {
    /// Whether a correct sender could never have sent this (the session stops), as opposed to
    /// content this device's own settings do not keep (it is dropped quietly).
    #[must_use]
    pub const fn is_protocol_error(self) -> bool {
        matches!(
            self,
            Self::FileRef
                | Self::Empty
                | Self::TooManyReps
                | Self::ImageFormat
                | Self::ImageSignature
                | Self::ImageDimensions
                | Self::ImageOverSyncLimit
        )
    }
}

/// Checks received representations and returns them as they are kept: links other than
/// `http`, `https` and `mailto` become plain text, HTML and RTF are sanitized (or dropped when
/// they cannot be read), image sizes are read from the image itself.
///
/// # Errors
///
/// [`ContentRejection`] when the item is refused.
pub fn check_content(
    reps: Vec<Representation>,
    policy: &FilterPolicy,
) -> Result<Vec<Representation>, ContentRejection> {
    if reps.is_empty() {
        return Err(ContentRejection::Empty);
    }
    if reps.len() > MAX_REPS {
        return Err(ContentRejection::TooManyReps);
    }
    let reps = reps
        .into_iter()
        .map(|rep| checked_rep(rep, policy))
        .collect::<Result<Vec<_>, _>>()?;
    for rep in &reps {
        let text = rep.search_text();
        if policy.ignore_patterns.is_match(&text) {
            return Err(ContentRejection::IgnoredPattern);
        }
        if policy.detect_sensitive && detect_sensitive(&text).is_some() {
            return Err(ContentRejection::Sensitive);
        }
    }
    Ok(reps)
}

fn checked_rep(
    rep: Representation,
    policy: &FilterPolicy,
) -> Result<Representation, ContentRejection> {
    let checked = match rep {
        Representation::FileRef { .. } => return Err(ContentRejection::FileRef),
        Representation::Image { format, bytes, .. } => return checked_image(format, bytes, policy),
        Representation::PlainText(text) => Representation::PlainText(text),
        Representation::Url { url, title } => {
            if is_allowed_url(url.expose()) {
                Representation::Url { url, title }
            } else {
                Representation::PlainText(url)
            }
        }
        Representation::RichText { rtf, html, plain } => Representation::RichText {
            rtf: rtf.and_then(|rtf| sanitize_rtf(rtf.expose()).map(SecretBytes::new)),
            html: html.and_then(|html| sanitize_html(html.expose()).map(SecretString::new)),
            plain,
        },
    };
    if !policy.record_text {
        return Err(ContentRejection::KindDisabled);
    }
    if checked.size() > policy.max_text_bytes {
        return Err(ContentRejection::TextTooLarge);
    }
    Ok(checked)
}

fn checked_image(
    format: ImageFormat,
    bytes: SecretBytes,
    policy: &FilterPolicy,
) -> Result<Representation, ContentRejection> {
    if !policy.record_images {
        return Err(ContentRejection::KindDisabled);
    }
    if !matches!(format, ImageFormat::Png | ImageFormat::Jpeg) {
        return Err(ContentRejection::ImageFormat);
    }
    if bytes.len() > MAX_SYNC_IMAGE_BYTES {
        return Err(ContentRejection::ImageOverSyncLimit);
    }
    if bytes.len() > policy.max_image_bytes {
        return Err(ContentRejection::ImageTooLarge);
    }
    let (width, height) =
        image_size(format, bytes.expose()).ok_or(ContentRejection::ImageSignature)?;
    let side = 1..=MAX_IMAGE_SIDE;
    if !side.contains(&width) || !side.contains(&height) {
        return Err(ContentRejection::ImageDimensions);
    }
    Ok(Representation::Image {
        format,
        width,
        height,
        bytes,
    })
}

/// Whether a link may stay a link: `http://`, `https://` or `mailto:`, with no spaces, control
/// characters or direction overrides.
#[must_use]
pub fn is_allowed_url(url: &str) -> bool {
    let hidden = url
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || is_direction_mark(c));
    let lower = url.to_ascii_lowercase();
    !hidden
        && ["http://", "https://", "mailto:"]
            .iter()
            .any(|scheme| lower.starts_with(scheme))
}

fn is_direction_mark(c: char) -> bool {
    matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Width and height read from the image's own header; `None` when its bytes do not start like
/// `format` or the size is not where the format puts it.
#[must_use]
pub fn image_size(format: ImageFormat, bytes: &[u8]) -> Option<(u32, u32)> {
    match format {
        ImageFormat::Png => png_size(bytes),
        ImageFormat::Jpeg => jpeg_size(bytes),
        ImageFormat::Tiff | ImageFormat::Gif => None,
    }
}

fn be_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn be_u16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

/// The size in the PNG header chunk, which must come first.
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if !bytes.starts_with(PNG_SIGNATURE) || bytes.get(12..16)? != b"IHDR" {
        return None;
    }
    Some((be_u32(bytes, 16)?, be_u32(bytes, 20)?))
}

/// The size in the first JPEG frame header (SOF0 to SOF15, without the DHT, JPG and DAC markers
/// that share the range).
fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if !bytes.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut pos = 2;
    loop {
        if *bytes.get(pos)? != 0xff {
            return None;
        }
        let marker = *bytes.get(pos + 1)?;
        match marker {
            // A fill byte before the marker.
            0xff => pos += 1,
            // Markers without a length.
            0x01 | 0xd0..=0xd7 => pos += 2,
            // Another image start, the end, or image data before any frame header.
            0xd8..=0xda => return None,
            _ => {
                let len = usize::from(be_u16(bytes, pos + 2)?);
                if len < 2 {
                    return None;
                }
                if (0xc0..=0xcf).contains(&marker) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
                    let height = be_u16(bytes, pos + 5)?;
                    let width = be_u16(bytes, pos + 7)?;
                    return Some((u32::from(width), u32::from(height)));
                }
                pos += 2 + len;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_and_jpeg_sizes_are_read_from_their_headers() {
        let mut png = PNG_SIGNATURE.to_vec();
        png.extend_from_slice(&[0, 0, 0, 13]);
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&[0, 0, 0, 3, 0, 0, 0, 2]);
        let jpeg = [
            0xff, 0xd8, 0xff, 0xff, 0xd0, 0xff, 0xe0, 0x00, 0x04, 0x00, 0x00, 0xff, 0xc0, 0x00,
            0x0b, 0x08, 0x00, 0x02, 0x00, 0x03, 0x01, 0x01, 0x11, 0x00,
        ];

        assert_eq!(image_size(ImageFormat::Png, &png), Some((3, 2)));
        assert_eq!(image_size(ImageFormat::Jpeg, &jpeg), Some((3, 2)));
        assert_eq!(image_size(ImageFormat::Gif, b"GIF89a"), None);
        assert_eq!(image_size(ImageFormat::Png, &jpeg), None);
        assert_eq!(image_size(ImageFormat::Jpeg, &png), None);
    }

    #[test]
    fn broken_jpeg_headers_are_refused() {
        for jpeg in [
            &[0xff, 0xd8, 0x00][..],
            &[0xff, 0xd8, 0xff, 0xda, 0x00, 0x02][..],
            &[0xff, 0xd8, 0xff, 0xe0, 0x00, 0x01][..],
            &[0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10][..],
            &[0xff, 0xd8, 0xff, 0xc0, 0x00, 0x08, 0x08, 0x00][..],
        ] {
            assert_eq!(jpeg_size(jpeg), None, "{jpeg:02x?}");
        }
    }

    #[test]
    fn only_web_and_mail_links_stay_links() {
        for url in [
            "https://example.com",
            "HTTP://example.com/a",
            "mailto:demo@example.com",
        ] {
            assert!(is_allowed_url(url), "{url}");
        }
        for url in [
            "javascript:alert(1)",
            "file:///etc/hosts",
            "https://exa mple.com",
            "https://example.com/\u{202e}gpj.exe",
            "https://example.com/\n",
            "data:text/html,x",
        ] {
            assert!(!is_allowed_url(url), "{url}");
        }
    }

    #[test]
    fn which_rejections_stop_the_session() {
        assert!(ContentRejection::FileRef.is_protocol_error());
        assert!(ContentRejection::ImageOverSyncLimit.is_protocol_error());
        assert!(!ContentRejection::Sensitive.is_protocol_error());
        assert!(!ContentRejection::ImageTooLarge.is_protocol_error());
    }
}
