//! What lists show of an item's content: a short preview and the image size.

use crate::{Representation, primary_rep};

/// Characters of text kept for previews.
pub const PREVIEW_CHARS: usize = 300;

/// The preview of an item holding `reps`: the first [`PREVIEW_CHARS`] characters of its text, the
/// file names (one per line) for copied files, empty for images.
#[must_use]
pub fn preview_text(reps: &[Representation]) -> String {
    match primary_rep(reps) {
        Some(Representation::FileRef { names }) => names
            .iter()
            .map(|url| file_name(url))
            .collect::<Vec<_>>()
            .join("\n"),
        Some(rep) => rep.search_text().chars().take(PREVIEW_CHARS).collect(),
        None => String::new(),
    }
}

/// Width and height of the first image among `reps`, if any.
#[must_use]
pub fn image_size(reps: &[Representation]) -> Option<(u32, u32)> {
    reps.iter().find_map(|rep| match rep {
        Representation::Image { width, height, .. } => Some((*width, *height)),
        _ => None,
    })
}

/// The last path segment of a `file://` URL, percent-decoded.
fn file_name(url: &str) -> String {
    let path = url
        .strip_prefix("file://")
        .unwrap_or(url)
        .trim_end_matches('/');
    let last = path.rsplit('/').next().unwrap_or(path);
    percent_decode(last)
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ImageFormat, SecretBytes, SecretString};

    #[test]
    fn file_names_are_decoded_from_urls() {
        assert_eq!(
            file_name("file:///tmp/supercy-test/Demo%20File.txt"),
            "Demo File.txt"
        );
        assert_eq!(file_name("file:///tmp/supercy-test/folder/"), "folder");
        assert_eq!(file_name("file:///tmp/%E7%A4%BA%E4%BE%8B.txt"), "示例.txt");
        assert_eq!(percent_decode("100%"), "100%");
    }

    #[test]
    fn previews_cut_text_list_files_and_leave_images_empty() {
        let long = "x".repeat(PREVIEW_CHARS + 5);
        assert_eq!(
            preview_text(&[Representation::PlainText(SecretString::new(long))]).len(),
            PREVIEW_CHARS
        );
        let files = Representation::FileRef {
            names: vec!["file:///a/One.txt".into(), "file:///b/Two%20B".into()],
        };
        assert_eq!(preview_text(&[files]), "One.txt\nTwo B");
        let image = Representation::Image {
            format: ImageFormat::Png,
            width: 3,
            height: 4,
            bytes: SecretBytes::new(vec![1]),
        };
        assert_eq!(preview_text(std::slice::from_ref(&image)), "");
        assert_eq!(preview_text(&[]), "");
        assert_eq!(image_size(&[image]), Some((3, 4)));
        assert_eq!(image_size(&[]), None);
    }
}
