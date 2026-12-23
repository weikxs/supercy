//! What lists show of an item's content: a short preview and the image size.

use crate::{Representation, primary_rep};

/// Characters of text kept for previews.
pub const PREVIEW_CHARS: usize = 300;

/// The preview of an item holding `reps`: the first [`PREVIEW_CHARS`] characters of its text, or
/// of the file names (one per line) for copied files; empty for images.
#[must_use]
pub fn preview_text(reps: &[Representation]) -> String {
    match primary_rep(reps) {
        Some(Representation::FileRef { names }) => file_lines(names),
        Some(rep) => rep.search_text().chars().take(PREVIEW_CHARS).collect(),
        None => String::new(),
    }
}

/// The decoded file names of `urls`, one per line, cut to [`PREVIEW_CHARS`] characters.
/// Names past the cut are not decoded.
fn file_lines(urls: &[String]) -> String {
    let mut out = String::new();
    let mut chars = 0;
    for (i, url) in urls.iter().enumerate() {
        let separator = (i > 0).then_some('\n');
        for c in separator.into_iter().chain(file_name(url).chars()) {
            if chars == PREVIEW_CHARS {
                return out;
            }
            out.push(c);
            chars += 1;
        }
    }
    out
}

/// Width and height of the first image among `reps`, if any.
#[must_use]
pub fn image_size(reps: &[Representation]) -> Option<(u32, u32)> {
    reps.iter().find_map(|rep| match rep {
        Representation::Image { width, height, .. } => Some((*width, *height)),
        _ => None,
    })
}

/// The last path segment of a `file://` URL, percent-decoded. Control characters (a decoded
/// `%0A`, say) are shown as U+FFFD so a name always stays on its line.
fn file_name(url: &str) -> String {
    let path = url
        .strip_prefix("file://")
        .unwrap_or(url)
        .trim_end_matches('/');
    let last = path.rsplit('/').next().unwrap_or(path);
    percent_decode(last)
        .chars()
        .map(|c| if c.is_control() { '\u{FFFD}' } else { c })
        .collect()
}

/// Decodes `%XX` escapes with exactly two hex digits; anything else stays as written.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex_digit = |at: usize| {
            bytes
                .get(at)
                .and_then(|b| char::from(*b).to_digit(16))
                .and_then(|d| u8::try_from(d).ok())
        };
        let hex = hex_digit(i + 1)
            .zip(hex_digit(i + 2))
            .map(|(hi, lo)| hi * 16 + lo);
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
    fn only_two_digit_escapes_decode_and_control_characters_are_replaced() {
        assert_eq!(percent_decode("a%+fb%-1c%2"), "a%+fb%-1c%2");
        assert_eq!(percent_decode("%41%4a%4A"), "AJJ");
        assert_eq!(
            file_name("file:///tmp/one%0Atwo%09three%00.txt"),
            "one\u{FFFD}two\u{FFFD}three\u{FFFD}.txt"
        );
    }

    #[test]
    fn file_previews_are_cut_to_the_preview_length() {
        let names: Vec<String> = (0..1_000)
            .map(|i| format!("file:///tmp/supercy-test/demo-file-{i}.txt"))
            .collect();

        let preview = preview_text(&[Representation::FileRef { names }]);

        assert_eq!(preview.chars().count(), PREVIEW_CHARS);
        assert!(preview.starts_with("demo-file-0.txt\ndemo-file-1.txt\n"));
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
