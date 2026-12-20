//! A history item as the formats put back on the Windows clipboard.

use cy_ffi::{ImageFormat, PasteRepresentation};

use crate::snapshot::{cf, name};
use crate::{files, html, image, text};

/// Which clipboard format: a standard number or a registered name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A standard format (`CF_UNICODETEXT`, `CF_DIB`, `CF_HDROP`).
    Standard(u32),
    /// A registered format such as `HTML Format`.
    Registered(&'static str),
}

/// One format with its data, ready for the clipboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    /// The format.
    pub target: Target,
    /// The data, in the format's own encoding.
    pub data: Vec<u8>,
}

/// `TIFF` (`CF_TIFF`).
const CF_TIFF: u32 = 6;

/// The formats for an item's representations; with `plain_text` only its text.
#[must_use]
pub fn outputs(representations: &[PasteRepresentation], plain_text: bool) -> Vec<Output> {
    let mut out = Vec::new();
    if plain_text {
        if let Some(text) = plain_text_of(representations) {
            out.push(unicode(&text));
        }
        return out;
    }
    for representation in representations {
        out.extend(outputs_of(representation));
    }
    if !out
        .iter()
        .any(|output| output.target == Target::Standard(cf::UNICODE_TEXT))
        && let Some(text) = plain_text_of(representations)
    {
        out.push(unicode(&text));
    }
    out
}

fn outputs_of(representation: &PasteRepresentation) -> Vec<Output> {
    match representation {
        PasteRepresentation::PlainText { text } => vec![unicode(text)],
        PasteRepresentation::RichText { rtf, html, plain } => {
            let mut out = Vec::new();
            if let Some(rtf) = rtf {
                let mut data = rtf.clone();
                data.push(0);
                out.push(registered(name::RTF, data));
            }
            if let Some(html) = html {
                out.push(registered(name::HTML, html::cf_html(html)));
            }
            out.push(unicode(plain));
            out
        }
        PasteRepresentation::Url { url, .. } => {
            vec![unicode(url), registered(name::URL, text::to_utf16le(url))]
        }
        PasteRepresentation::Image { format, bytes, .. } => image_outputs(*format, bytes),
        PasteRepresentation::FileRef { names } => {
            let paths: Vec<String> = names.iter().filter_map(|url| files::path_of(url)).collect();
            if paths.is_empty() {
                Vec::new()
            } else {
                vec![Output {
                    target: Target::Standard(cf::HDROP),
                    data: files::drop_files(&paths),
                }]
            }
        }
    }
}

/// PNG for apps that read it, and a bitmap for the rest; other encodings as they are.
fn image_outputs(format: ImageFormat, bytes: &[u8]) -> Vec<Output> {
    match format {
        ImageFormat::Png => {
            let mut out = vec![registered(name::PNG, bytes.to_vec())];
            if let Some(dib) = image::dib_from_png(bytes) {
                out.push(Output {
                    target: Target::Standard(cf::DIB),
                    data: dib,
                });
            }
            out
        }
        ImageFormat::Jpeg => vec![registered(name::JPEG, bytes.to_vec())],
        ImageFormat::Gif => vec![registered(name::GIF, bytes.to_vec())],
        ImageFormat::Tiff => vec![Output {
            target: Target::Standard(CF_TIFF),
            data: bytes.to_vec(),
        }],
    }
}

/// The text of an item for a plain-text paste: its text, link or file names.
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
                    .join("\r\n"),
            ),
            PasteRepresentation::Image { .. } => None,
        })
}

/// The formats that mark what Supercy writes for sync as transient (M3, T13): clipboard monitors
/// leave it alone, and Windows keeps it out of the clipboard history and off the cloud clipboard,
/// so an item from another device goes no further than this PC's clipboard.
#[must_use]
pub fn transient_markers() -> Vec<Output> {
    let zero = 0u32.to_le_bytes().to_vec();
    vec![
        registered(name::EXCLUDE, zero.clone()),
        registered(name::HISTORY, zero.clone()),
        registered(name::CLOUD, zero),
    ]
}

fn unicode(text: &str) -> Output {
    Output {
        target: Target::Standard(cf::UNICODE_TEXT),
        data: text::to_utf16le(text),
    }
}

fn registered(name: &'static str, data: Vec<u8>) -> Output {
    Output {
        target: Target::Registered(name),
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn targets(outputs: &[Output]) -> Vec<Target> {
        outputs.iter().map(|output| output.target.clone()).collect()
    }

    #[test]
    fn writes_for_sync_are_marked_transient() {
        let markers = transient_markers();
        assert_eq!(
            targets(&markers),
            [
                Target::Registered(name::EXCLUDE),
                Target::Registered(name::HISTORY),
                Target::Registered(name::CLOUD)
            ]
        );
        assert!(markers.iter().all(|marker| marker.data == [0, 0, 0, 0]));
    }

    #[test]
    fn rich_text_puts_rtf_html_and_text_or_only_text() {
        let rich = [PasteRepresentation::RichText {
            rtf: Some(b"{\\rtf1 a}".to_vec()),
            html: Some("<b>a</b>".into()),
            plain: "a".into(),
        }];
        let all = outputs(&rich, false);
        assert_eq!(
            targets(&all),
            [
                Target::Registered(name::RTF),
                Target::Registered(name::HTML),
                Target::Standard(cf::UNICODE_TEXT)
            ]
        );
        assert_eq!(all[0].data.last(), Some(&0), "RTF ends with a NUL");
        assert_eq!(
            html::document_of(&all[1].data).map(|d| d.contains("<b>a</b>")),
            Some(true)
        );
        let plain = outputs(&rich, true);
        assert_eq!(targets(&plain), [Target::Standard(cf::UNICODE_TEXT)]);
        assert_eq!(text::from_utf16le(&plain[0].data), "a");
    }

    #[test]
    fn links_are_text_and_a_url() {
        let link = [PasteRepresentation::Url {
            url: "https://example.com".into(),
            title: None,
        }];
        assert_eq!(
            targets(&outputs(&link, false)),
            [
                Target::Standard(cf::UNICODE_TEXT),
                Target::Registered(name::URL)
            ]
        );
    }

    #[test]
    fn png_images_also_go_as_a_bitmap() {
        let png = image::encode_png(&image::Rgba {
            width: 1,
            height: 1,
            pixels: vec![1, 2, 3, 255],
        })
        .unwrap();
        let picture = [PasteRepresentation::Image {
            format: ImageFormat::Png,
            width: 1,
            height: 1,
            bytes: png,
        }];
        assert_eq!(
            targets(&outputs(&picture, false)),
            [Target::Registered(name::PNG), Target::Standard(cf::DIB)]
        );
        assert!(outputs(&picture, true).is_empty(), "an image has no text");
    }

    #[test]
    fn files_go_as_a_drop_list_or_as_their_paths() {
        let copied = [PasteRepresentation::FileRef {
            names: vec!["file:///C:/a.txt".into(), "file:///C:/b.txt".into()],
        }];
        let all = outputs(&copied, false);
        assert_eq!(
            targets(&all),
            [
                Target::Standard(cf::HDROP),
                Target::Standard(cf::UNICODE_TEXT)
            ]
        );
        assert_eq!(text::from_utf16le(&all[1].data), "C:\\a.txt\r\nC:\\b.txt");
        let broken = [PasteRepresentation::FileRef {
            names: vec!["https://example.com".into()],
        }];
        assert_eq!(
            targets(&outputs(&broken, false)),
            [Target::Standard(cf::UNICODE_TEXT)]
        );
    }
}
