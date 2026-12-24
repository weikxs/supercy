//! What the Windows clipboard holds, as the entries the core reads.
//!
//! The shell lists the formats on the clipboard and reads only the ones named here (reading a
//! format can make the source app render it); everything else is passed by name, so markers and
//! ignored types still work.

use cy_ffi::{ClipEntry, ClipboardSnapshot, SourceApp};

use crate::{files, html, image, text};

/// Standard clipboard format numbers.
pub mod cf {
    /// UTF-16 text.
    pub const UNICODE_TEXT: u32 = 13;
    /// A device-independent bitmap.
    pub const DIB: u32 = 8;
    /// A device-independent bitmap with a V5 header.
    pub const DIBV5: u32 = 17;
    /// A list of copied files.
    pub const HDROP: u32 = 15;
}

/// Type names the core knows, as Windows apps register them.
pub mod name {
    /// Text, converted to UTF-8 (`CF_UNICODETEXT`).
    pub const TEXT: &str = "CF_UNICODETEXT";
    /// HTML behind a header of offsets.
    pub const HTML: &str = "HTML Format";
    /// RTF.
    pub const RTF: &str = "Rich Text Format";
    /// A link, as UTF-16.
    pub const URL: &str = "UniformResourceLocatorW";
    /// PNG.
    pub const PNG: &str = "PNG";
    /// JPEG.
    pub const JPEG: &str = "JFIF";
    /// GIF.
    pub const GIF: &str = "GIF";
    /// One copied file, as a file URL (the name the core uses on every platform).
    pub const FILE_URL: &str = "public.file-url";
    /// Clipboard monitors must leave this content alone (password managers set it).
    pub const EXCLUDE: &str = "ExcludeClipboardContentFromMonitorProcessing";
    /// The older form of [`EXCLUDE`]: clipboard viewers must leave this content alone.
    pub const VIEWER_IGNORE: &str = "Clipboard Viewer Ignore";
    /// A DWORD; 0 keeps the content out of clipboard history.
    pub const HISTORY: &str = "CanIncludeInClipboardHistory";
    /// A DWORD; 0 keeps the content off the cloud clipboard (other PCs of the account).
    pub const CLOUD: &str = "CanUploadToCloudClipboard";
}

/// The largest entry read, as on macOS; larger ones are passed by size only.
pub const MAX_ENTRY_BYTES: usize = 16 * 1024 * 1024;
/// The largest bitmap read: it is converted to a much smaller PNG, so a 4K screen (33 MB) or a
/// large photo is still kept. About 40 million pixels.
pub const MAX_BITMAP_BYTES: usize = 160 * 1024 * 1024;

impl Format {
    /// Whether this is a bitmap (`CF_DIB` or `CF_DIBV5`); Windows offers each as the other, so
    /// only the first one listed is read.
    #[must_use]
    pub fn is_bitmap(&self) -> bool {
        self.name.is_none() && matches!(self.id, cf::DIB | cf::DIBV5)
    }

    /// The most data read for this format.
    #[must_use]
    pub fn read_limit(&self) -> usize {
        if self.is_bitmap() {
            MAX_BITMAP_BYTES
        } else {
            MAX_ENTRY_BYTES
        }
    }

    /// Whether this is one of the "do not record" markers, which are read before anything else.
    #[must_use]
    pub fn is_marker(&self) -> bool {
        self.name
            .as_deref()
            .is_some_and(|label| is_exclusion(label) || label.eq_ignore_ascii_case(name::HISTORY))
    }
}

/// Whether a marker's mere presence hides the content from clipboard monitors and viewers.
fn is_exclusion(label: &str) -> bool {
    label.eq_ignore_ascii_case(name::EXCLUDE) || label.eq_ignore_ascii_case(name::VIEWER_IGNORE)
}

/// Whether the markers forbid recording: content hidden from clipboard monitors or viewers, or
/// kept out of clipboard history (a DWORD of 0). Then nothing else is read, so secrets never
/// reach memory.
#[must_use]
pub fn recording_forbidden(markers: &[(Format, Content)]) -> bool {
    markers
        .iter()
        .any(|(format, content)| match format.name.as_deref() {
            Some(label) if is_exclusion(label) => true,
            Some(label) if label.eq_ignore_ascii_case(name::HISTORY) => match content {
                Content::Data(bytes) => bytes.get(..4).is_some_and(|dword| dword == [0, 0, 0, 0]),
                _ => false,
            },
            _ => false,
        })
}

/// The registered formats whose data is read; standard ones are chosen by number.
const READ: &[&str] = &[
    name::HTML,
    name::RTF,
    name::URL,
    name::PNG,
    name::JPEG,
    name::GIF,
    name::EXCLUDE,
    name::VIEWER_IGNORE,
    name::HISTORY,
];

/// One format on the clipboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Format {
    /// Its number.
    pub id: u32,
    /// Its registered name; `None` for standard formats.
    pub name: Option<String>,
}

impl Format {
    /// Whether the shell should read this format's data.
    #[must_use]
    pub fn is_read(&self) -> bool {
        match &self.name {
            Some(name) => READ.iter().any(|read| read.eq_ignore_ascii_case(name)),
            None => matches!(self.id, cf::UNICODE_TEXT | cf::DIB | cf::DIBV5 | cf::HDROP),
        }
    }
}

/// A format with what the shell read of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    /// The bytes (for `CF_HDROP`, see [`Content::Files`]).
    Data(Vec<u8>),
    /// Larger than [`MAX_ENTRY_BYTES`]: only its size.
    TooLarge(u64),
    /// The paths of a `CF_HDROP` list.
    Files(Vec<String>),
    /// Not read (not a format the core uses).
    Unread,
}

/// The clipboard as the core's snapshot: text as UTF-8, HTML without its header, bitmaps as PNG
/// (only when no PNG was read already: a PNG too large or not read leaves the bitmap to stand
/// in), files as file URLs, plus a thumbnail for an image.
#[must_use]
pub fn snapshot(
    formats: Vec<(Format, Content)>,
    front_app: Option<SourceApp>,
    now_ms: u64,
) -> ClipboardSnapshot {
    let has_png = formats.iter().any(|(format, content)| {
        is_named(format, name::PNG) && matches!(content, Content::Data(_))
    });
    let mut entries = Vec::new();
    for (format, content) in formats {
        entries.extend(entries_of(&format, content, has_png));
    }
    if let Some(small) = thumbnail_of(&entries) {
        entries.push(entry(&cy_ffi::thumbnail_type(), small));
    }
    ClipboardSnapshot {
        entries,
        front_app,
        captured_at_ms: now_ms,
    }
}

fn entries_of(format: &Format, content: Content, has_png: bool) -> Vec<ClipEntry> {
    let type_id = type_name(format);
    match content {
        Content::Unread => vec![ClipEntry {
            type_id,
            data: None,
            size: 0,
        }],
        Content::TooLarge(size) => vec![ClipEntry {
            type_id,
            data: None,
            size,
        }],
        Content::Files(paths) => paths
            .iter()
            .map(|path| entry(name::FILE_URL, files::file_url(path).into_bytes()))
            .collect(),
        Content::Data(bytes) => match format.id {
            cf::UNICODE_TEXT => vec![entry(name::TEXT, text::from_utf16le(&bytes).into_bytes())],
            cf::DIB | cf::DIBV5 if has_png => Vec::new(),
            cf::DIB | cf::DIBV5 => image::png_from_dib(&bytes)
                .map(|png| entry(name::PNG, png))
                .into_iter()
                .collect(),
            _ if is_named(format, name::URL) => {
                vec![entry(name::URL, text::from_utf16le(&bytes).into_bytes())]
            }
            _ if is_named(format, name::HTML) => html::document_of(&bytes)
                .map(|document| entry(name::HTML, document.into_bytes()))
                .into_iter()
                .collect(),
            _ if is_named(format, name::RTF) => {
                vec![entry(name::RTF, text::until_nul(&bytes).to_vec())]
            }
            _ => vec![entry(&type_id, bytes)],
        },
    }
}

/// The name the core sees: the registered name, or `CF_<number>` for a standard format.
fn type_name(format: &Format) -> String {
    format.name.clone().unwrap_or_else(|| match format.id {
        cf::UNICODE_TEXT => name::TEXT.to_owned(),
        id => format!("CF_{id}"),
    })
}

fn is_named(format: &Format, wanted: &str) -> bool {
    format
        .name
        .as_deref()
        .is_some_and(|name| name.eq_ignore_ascii_case(wanted))
}

fn entry(type_id: &str, data: Vec<u8>) -> ClipEntry {
    let size = u64::try_from(data.len()).unwrap_or(u64::MAX);
    ClipEntry {
        type_id: type_id.to_owned(),
        data: Some(data),
        size,
    }
}

/// A small PNG of the first PNG, made once at copy time so the list never decodes the full image.
fn thumbnail_of(entries: &[ClipEntry]) -> Option<Vec<u8>> {
    let png = entries
        .iter()
        .filter(|entry| entry.type_id == name::PNG)
        .find_map(|entry| entry.data.as_deref())?;
    image::thumbnail(png, image::THUMBNAIL_PIXELS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn standard(id: u32) -> Format {
        Format { id, name: None }
    }

    fn named(id: u32, name: &str) -> Format {
        Format {
            id,
            name: Some(name.to_owned()),
        }
    }

    fn find<'a>(snapshot: &'a ClipboardSnapshot, type_id: &str) -> Option<&'a [u8]> {
        snapshot
            .entries
            .iter()
            .find(|entry| entry.type_id == type_id)?
            .data
            .as_deref()
    }

    #[test]
    fn only_formats_the_core_uses_are_read() {
        assert!(standard(cf::UNICODE_TEXT).is_read());
        assert!(standard(cf::HDROP).is_read());
        assert!(
            !standard(1).is_read(),
            "CF_TEXT is a copy of CF_UNICODETEXT"
        );
        assert!(named(0xC100, "html format").is_read());
        assert!(named(0xC101, name::EXCLUDE).is_read());
        assert!(!named(0xC102, "Some App Private Format").is_read());
    }

    #[test]
    fn text_html_and_links_become_utf8() {
        let formats = vec![
            (
                standard(cf::UNICODE_TEXT),
                Content::Data(text::to_utf16le("示例")),
            ),
            (
                named(0xC100, name::HTML),
                Content::Data(html::cf_html("<b>示例</b>")),
            ),
            (
                named(0xC101, name::URL),
                Content::Data(text::to_utf16le("https://example.com")),
            ),
            (
                named(0xC102, name::RTF),
                Content::Data(b"{\\rtf1 x}\0".to_vec()),
            ),
            (named(0xC103, "Private"), Content::Unread),
        ];
        let snapshot = snapshot(formats, None, 7);
        assert_eq!(find(&snapshot, name::TEXT), Some("示例".as_bytes()));
        let html = String::from_utf8(find(&snapshot, name::HTML).unwrap().to_vec()).unwrap();
        assert!(html.contains("<b>示例</b>") && !html.starts_with("Version"));
        assert_eq!(
            find(&snapshot, name::URL),
            Some("https://example.com".as_bytes())
        );
        assert_eq!(find(&snapshot, name::RTF), Some(b"{\\rtf1 x}".as_slice()));
        assert!(
            snapshot
                .entries
                .iter()
                .any(|entry| entry.type_id == "Private" && entry.data.is_none())
        );
        assert_eq!(snapshot.captured_at_ms, 7);
    }

    #[test]
    fn files_become_one_file_url_each() {
        let snapshot = snapshot(
            vec![(
                standard(cf::HDROP),
                Content::Files(vec![r"C:\a.txt".into(), r"C:\b.txt".into()]),
            )],
            None,
            0,
        );
        let urls: Vec<_> = snapshot
            .entries
            .iter()
            .filter(|entry| entry.type_id == name::FILE_URL)
            .collect();
        assert_eq!(urls.len(), 2);
        assert_eq!(
            urls[0].data.as_deref(),
            Some(b"file:///C:/a.txt".as_slice())
        );
    }

    #[test]
    fn a_bitmap_becomes_png_with_a_thumbnail_unless_png_is_there() {
        let png = image::encode_png(&image::Rgba {
            width: 320,
            height: 160,
            pixels: vec![9; 320 * 160 * 4],
        })
        .unwrap();
        let dib = image::dib_from_png(&png).unwrap();
        let converted = snapshot(
            vec![(standard(cf::DIB), Content::Data(dib.clone()))],
            None,
            0,
        );
        assert!(find(&converted, name::PNG).is_some());
        let thumb =
            image::decode_png(find(&converted, &cy_ffi::thumbnail_type()).unwrap()).unwrap();
        assert_eq!((thumb.width, thumb.height), (160, 80));

        let both = snapshot(
            vec![
                (standard(cf::DIB), Content::Data(dib)),
                (named(0xC100, name::PNG), Content::Data(png.clone())),
            ],
            None,
            0,
        );
        let pngs: Vec<_> = both
            .entries
            .iter()
            .filter(|entry| entry.type_id == name::PNG)
            .collect();
        assert_eq!(
            pngs.len(),
            1,
            "the app's own PNG is kept, the bitmap is not converted"
        );
        assert_eq!(pngs[0].data.as_deref(), Some(png.as_slice()));
    }

    #[test]
    fn a_bitmap_is_converted_when_the_png_was_not_read() {
        let png = image::encode_png(&image::Rgba {
            width: 4,
            height: 4,
            pixels: vec![9; 4 * 4 * 4],
        })
        .unwrap();
        let dib = image::dib_from_png(&png).unwrap();
        for unread in [Content::TooLarge(40_000_000), Content::Unread] {
            let snapshot = snapshot(
                vec![
                    (standard(cf::DIB), Content::Data(dib.clone())),
                    (named(0xC100, name::PNG), unread),
                ],
                None,
                0,
            );
            assert!(
                snapshot
                    .entries
                    .iter()
                    .any(|entry| entry.type_id == name::PNG && entry.data.is_some()),
                "the bitmap stands in for a PNG that was not read"
            );
        }
    }

    #[test]
    fn markers_say_when_nothing_may_be_read() {
        let exclude = (named(0xC100, name::EXCLUDE), Content::Unread);
        let keep_out = (
            named(0xC101, name::HISTORY),
            Content::Data(vec![0, 0, 0, 0]),
        );
        let allowed = (
            named(0xC101, name::HISTORY),
            Content::Data(vec![1, 0, 0, 0]),
        );
        let viewer_ignore = (named(0xC102, "clipboard viewer ignore"), Content::Unread);
        assert!(viewer_ignore.0.is_marker());
        assert!(recording_forbidden(&[viewer_ignore]));
        assert!(recording_forbidden(&[exclude]));
        assert!(recording_forbidden(&[keep_out]));
        assert!(!recording_forbidden(&[allowed]));
        assert!(!recording_forbidden(&[]));
        assert!(named(0, "canincludeinclipboardhistory").is_marker());
        assert!(!standard(cf::UNICODE_TEXT).is_marker());
        assert!(
            standard(cf::DIBV5).is_bitmap() && standard(cf::DIBV5).read_limit() > MAX_ENTRY_BYTES
        );
        assert_eq!(standard(cf::UNICODE_TEXT).read_limit(), MAX_ENTRY_BYTES);
    }

    #[test]
    fn large_and_marker_formats_are_passed_on() {
        let snapshot = snapshot(
            vec![
                (named(0xC100, name::EXCLUDE), Content::Data(Vec::new())),
                (named(0xC101, name::PNG), Content::TooLarge(40_000_000)),
            ],
            None,
            0,
        );
        assert!(
            snapshot
                .entries
                .iter()
                .any(|entry| entry.type_id == name::EXCLUDE)
        );
        let large = snapshot
            .entries
            .iter()
            .find(|entry| entry.type_id == name::PNG)
            .unwrap();
        assert_eq!((large.data.as_ref(), large.size), (None, 40_000_000));
    }
}
