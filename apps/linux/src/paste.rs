//! A history item as the MIME types put back on the X11 clipboard. GTK serves them, and offers
//! UTF-8 text under the X11 names (`UTF8_STRING`, `STRING`) as well.

use cy_ffi::{ImageFormat, PasteRepresentation};

use crate::capture::OWN_MARKER;
use crate::files;

/// UTF-8 text.
pub const TEXT: &str = "text/plain;charset=utf-8";
/// HTML.
pub const HTML: &str = "text/html";
/// RTF.
pub const RTF: &str = "text/rtf";
/// A list of file URLs.
pub const URI_LIST: &str = "text/uri-list";
/// Copied files as GNOME's and other file managers paste them.
pub const GNOME_FILES: &str = "x-special/gnome-copied-files";
/// The hint password managers add so that clipboard managers (Klipper, `CopyQ` and others) keep
/// the copy out of their history.
pub const PASSWORD_MANAGER_HINT: &str = "x-kde-passwordManagerHint";

/// One MIME type with its data, ready for the clipboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    /// The MIME type.
    pub mime: &'static str,
    /// The data.
    pub data: Vec<u8>,
}

/// The types for an item's representations; with `plain_text` only its text. Supercy's own
/// marker comes last, so the copy is not recorded again.
#[must_use]
pub fn outputs(representations: &[PasteRepresentation], plain_text: bool) -> Vec<Output> {
    let mut out = Vec::new();
    if plain_text {
        out.extend(plain_text_of(representations).map(|text| text_output(&text)));
    } else {
        for representation in representations {
            out.extend(outputs_of(representation));
        }
        if !out.iter().any(|output| output.mime == TEXT)
            && let Some(text) = plain_text_of(representations)
        {
            out.push(text_output(&text));
        }
    }
    if !out.is_empty() {
        out.push(Output {
            mime: OWN_MARKER,
            data: Vec::new(),
        });
    }
    out
}

fn outputs_of(representation: &PasteRepresentation) -> Vec<Output> {
    match representation {
        PasteRepresentation::PlainText { text } => vec![text_output(text)],
        PasteRepresentation::RichText { rtf, html, plain } => {
            let mut out = Vec::new();
            if let Some(html) = html {
                out.push(output(HTML, html.as_bytes().to_vec()));
            }
            if let Some(rtf) = rtf {
                out.push(output(RTF, rtf.clone()));
            }
            out.push(text_output(plain));
            out
        }
        PasteRepresentation::Url { url, .. } => vec![text_output(url)],
        PasteRepresentation::Image { format, bytes, .. } => {
            vec![output(image_mime(*format), bytes.clone())]
        }
        PasteRepresentation::FileRef { names } => {
            let urls: Vec<String> = names
                .iter()
                .filter(|url| files::path_of(url).is_some())
                .cloned()
                .collect();
            if urls.is_empty() {
                Vec::new()
            } else {
                vec![
                    output(URI_LIST, files::uri_list(&urls)),
                    output(GNOME_FILES, files::gnome_copied_files(&urls)),
                ]
            }
        }
    }
}

/// The MIME type of an image encoding.
#[must_use]
pub fn image_mime(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Png => "image/png",
        ImageFormat::Jpeg => "image/jpeg",
        ImageFormat::Gif => "image/gif",
        ImageFormat::Tiff => "image/tiff",
    }
}

/// The text of an item for a plain-text paste: its text, link or file paths.
#[must_use]
pub fn plain_text_of(representations: &[PasteRepresentation]) -> Option<String> {
    representations
        .iter()
        .find_map(|representation| match representation {
            PasteRepresentation::PlainText { text } => Some(text.clone()),
            PasteRepresentation::RichText { plain, .. } => Some(plain.clone()),
            PasteRepresentation::Url { url, .. } => Some(url.clone()),
            PasteRepresentation::FileRef { names } => Some(
                names
                    .iter()
                    .map(|url| files::path_of(url).unwrap_or_else(|| url.clone()))
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            PasteRepresentation::Image { .. } => None,
        })
}

/// What is added to an item from another device when it is written to the clipboard (M3): the
/// hint that keeps it out of other clipboard managers' history, as Windows keeps it out of the
/// clipboard history and macOS marks it transient. Supercy's own marker, which [`outputs`]
/// already adds, keeps it from being recorded and sent again.
#[must_use]
pub fn transient_markers() -> Vec<Output> {
    vec![output(PASSWORD_MANAGER_HINT, b"secret".to_vec())]
}

fn text_output(text: &str) -> Output {
    output(TEXT, text.as_bytes().to_vec())
}

fn output(mime: &'static str, data: Vec<u8>) -> Output {
    Output { mime, data }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mimes(outputs: &[Output]) -> Vec<&'static str> {
        outputs.iter().map(|output| output.mime).collect()
    }

    #[test]
    fn rich_text_puts_html_rtf_and_text_or_only_text() {
        let rich = [PasteRepresentation::RichText {
            rtf: Some(b"{\\rtf1 a}".to_vec()),
            html: Some("<b>a</b>".into()),
            plain: "a".into(),
        }];
        let all = outputs(&rich, false);
        assert_eq!(mimes(&all), [HTML, RTF, TEXT, OWN_MARKER]);
        assert_eq!(all[0].data, b"<b>a</b>");
        let plain = outputs(&rich, true);
        assert_eq!(mimes(&plain), [TEXT, OWN_MARKER]);
        assert_eq!(plain[0].data, b"a");
    }

    #[test]
    fn links_and_text_are_text() {
        let link = [PasteRepresentation::Url {
            url: "https://example.com".into(),
            title: None,
        }];
        assert_eq!(mimes(&outputs(&link, false)), [TEXT, OWN_MARKER]);
        let text = [PasteRepresentation::PlainText {
            text: "示例".into(),
        }];
        assert_eq!(outputs(&text, false)[0].data, "示例".as_bytes());
    }

    #[test]
    fn images_keep_their_encoding_and_have_no_text() {
        let picture = [PasteRepresentation::Image {
            format: ImageFormat::Jpeg,
            width: 1,
            height: 1,
            bytes: vec![0xFF, 0xD8],
        }];
        let all = outputs(&picture, false);
        assert_eq!(mimes(&all), ["image/jpeg", OWN_MARKER]);
        assert_eq!(all[0].data, [0xFF, 0xD8]);
        assert!(outputs(&picture, true).is_empty(), "an image has no text");
        assert_eq!(image_mime(ImageFormat::Png), "image/png");
        assert_eq!(image_mime(ImageFormat::Gif), "image/gif");
        assert_eq!(image_mime(ImageFormat::Tiff), "image/tiff");
    }

    #[test]
    fn files_go_as_uri_lists_and_as_their_paths() {
        let copied = [PasteRepresentation::FileRef {
            names: vec!["file:///tmp/a.txt".into(), "file:///tmp/b%20c.txt".into()],
        }];
        let all = outputs(&copied, false);
        assert_eq!(mimes(&all), [URI_LIST, GNOME_FILES, TEXT, OWN_MARKER]);
        assert_eq!(
            all[0].data,
            b"file:///tmp/a.txt\r\nfile:///tmp/b%20c.txt\r\n"
        );
        assert_eq!(all[2].data, b"/tmp/a.txt\n/tmp/b c.txt");
        let broken = [PasteRepresentation::FileRef {
            names: vec!["https://example.com".into()],
        }];
        assert_eq!(mimes(&outputs(&broken, false)), [TEXT, OWN_MARKER]);
    }

    #[test]
    fn nothing_to_paste_has_no_marker() {
        assert!(outputs(&[], false).is_empty());
    }

    #[test]
    fn items_from_other_devices_are_kept_out_of_clipboard_managers() {
        let markers = transient_markers();
        assert_eq!(mimes(&markers), [PASSWORD_MANAGER_HINT]);
        assert_eq!(markers[0].data, b"secret");
    }
}
