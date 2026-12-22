//! What the X11 clipboard holds, as the entries the core reads.
//!
//! The owner of the `CLIPBOARD` selection lists its targets (MIME types such as `text/html`,
//! or X11 names such as `UTF8_STRING`); the shell hands those names to the core's capture plan
//! and reads only the targets it asks for (a target is converted by the owning app on request).
//! Everything else is passed by name, so markers such as `x-kde-passwordManagerHint` and
//! ignored types still work.

use cy_ffi::{ClipEntry, ClipboardSnapshot, SourceApp};

use crate::image;

/// The target Supercy adds to what it puts on the clipboard itself, so its own writes (a paste
/// from the history) are not recorded again.
pub const OWN_MARKER: &str = "application/x-supercy-own";

/// The largest entry read, as on macOS and Windows; larger ones are passed by size only.
pub const MAX_ENTRY_BYTES: usize = 16 * 1024 * 1024;
/// The largest image read: it is kept as it is and thumbnailed, so a screenshot of a large
/// screen still fits.
pub const MAX_IMAGE_BYTES: usize = 64 * 1024 * 1024;

/// Targets every owner lists that are requests, not content.
const META_TARGETS: &[&str] = &[
    "TARGETS",
    "TIMESTAMP",
    "MULTIPLE",
    "SAVE_TARGETS",
    "DELETE",
    "INSERT_PROPERTY",
    "INSERT_SELECTION",
    "LENGTH",
];

/// Text targets whose data the core reads as UTF-8 (the X11 and MIME names it knows).
const TEXT_TARGETS: &[&str] = &[
    "UTF8_STRING",
    "text/plain;charset=utf-8",
    "text/plain",
    "text/html",
    "text/uri-list",
    "text/rtf",
];

/// The content targets of a `TARGETS` reply, in the owner's order, each once.
#[must_use]
pub fn listed(targets: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(targets.len());
    for target in targets {
        let meta = META_TARGETS.iter().any(|meta| *meta == target);
        if !meta && !target.is_empty() && !out.contains(&target) {
            out.push(target);
        }
    }
    out
}

/// Whether Supercy itself put this content on the clipboard.
#[must_use]
pub fn is_own(targets: &[String]) -> bool {
    targets.iter().any(|target| target == OWN_MARKER)
}

/// The most data read for `target`.
#[must_use]
pub fn read_limit(target: &str) -> usize {
    if target.starts_with("image/") {
        MAX_IMAGE_BYTES
    } else {
        MAX_ENTRY_BYTES
    }
}

/// A target with what the shell read of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    /// The bytes.
    Data(Vec<u8>),
    /// Larger than its read limit: only its size.
    TooLarge(u64),
    /// Not read (not wanted, or the owner refused it).
    Unread,
}

/// The clipboard as the core's snapshot: text as UTF-8, the rest as it is, plus a thumbnail
/// for a PNG image.
#[must_use]
pub fn snapshot(
    targets: Vec<(String, Content)>,
    front_app: Option<SourceApp>,
    now_ms: u64,
) -> ClipboardSnapshot {
    let mut entries: Vec<ClipEntry> = targets
        .into_iter()
        .map(|(target, content)| entry_of(target, content))
        .collect();
    if let Some(small) = thumbnail_of(&entries) {
        entries.push(entry(cy_ffi::thumbnail_type(), small));
    }
    ClipboardSnapshot {
        entries,
        front_app,
        captured_at_ms: now_ms,
    }
}

fn entry_of(target: String, content: Content) -> ClipEntry {
    match content {
        Content::Unread => ClipEntry {
            type_id: target,
            data: None,
            size: 0,
        },
        Content::TooLarge(size) => ClipEntry {
            type_id: target,
            data: None,
            size,
        },
        Content::Data(bytes) => {
            let is_text = TEXT_TARGETS
                .iter()
                .any(|text| text.eq_ignore_ascii_case(&target));
            let data = if is_text { utf8_text(bytes) } else { bytes };
            entry(target, data)
        }
    }
}

/// Text as UTF-8: UTF-16 with a byte order mark (as some browsers write `text/html`) is
/// converted, and trailing NULs are dropped.
#[must_use]
pub fn utf8_text(bytes: Vec<u8>) -> Vec<u8> {
    let little_endian = match bytes.get(..2) {
        Some([0xFF, 0xFE]) => Some(true),
        Some([0xFE, 0xFF]) => Some(false),
        _ => None,
    };
    let mut text = match little_endian {
        Some(little) => {
            let units: Vec<u16> = bytes[2..]
                .chunks_exact(2)
                .map(|pair| {
                    let pair = [pair[0], pair[1]];
                    if little {
                        u16::from_le_bytes(pair)
                    } else {
                        u16::from_be_bytes(pair)
                    }
                })
                .collect();
            String::from_utf16_lossy(&units).into_bytes()
        }
        None => bytes,
    };
    while text.last() == Some(&0) {
        text.pop();
    }
    text
}

fn entry(type_id: String, data: Vec<u8>) -> ClipEntry {
    let size = u64::try_from(data.len()).unwrap_or(u64::MAX);
    ClipEntry {
        type_id,
        data: Some(data),
        size,
    }
}

/// A small PNG of the first PNG, made once at copy time so the list never decodes the full image.
fn thumbnail_of(entries: &[ClipEntry]) -> Option<Vec<u8>> {
    let png = entries
        .iter()
        .find(|entry| entry.type_id.eq_ignore_ascii_case("image/png"))?
        .data
        .as_deref()?;
    image::thumbnail(png, image::THUMBNAIL_PIXELS)
}

/// The app a copy came from, from the `WM_CLASS` property of the window in front (`instance`,
/// NUL, `class`, NUL): the class names it, as ignore lists hold it.
#[must_use]
pub fn source_app(wm_class: &[u8]) -> Option<SourceApp> {
    let mut parts = wm_class
        .split(|byte| *byte == 0)
        .map(|part| String::from_utf8_lossy(part).trim().to_owned());
    let instance = parts.next().unwrap_or_default();
    let class = parts.next().filter(|class| !class.is_empty());
    let name = class.unwrap_or(instance);
    (!name.is_empty()).then(|| SourceApp {
        bundle_id: name.clone(),
        name,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use cy_ffi::{DropReason, IngestOutcome, SupercyEngine};

    use super::*;
    use crate::keystore::MemoryKeystore;

    const NOW: u64 = 1_700_000_000_000;

    fn engine() -> (tempfile::TempDir, Arc<SupercyEngine>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_string_lossy().into_owned();
        let engine = SupercyEngine::open(path, Arc::new(MemoryKeystore::default()), NOW).unwrap();
        (dir, engine)
    }

    fn names(targets: &[&str]) -> Vec<String> {
        targets.iter().map(|target| (*target).to_owned()).collect()
    }

    /// Reads what the plan asks for from `offered`, as the X11 shell does, and ingests it.
    fn capture(engine: &SupercyEngine, offered: &[(&str, &[u8])]) -> IngestOutcome {
        let targets = listed(names(&offered.iter().map(|(t, _)| *t).collect::<Vec<_>>()));
        let plan = engine
            .capture_plan(vec![targets.clone()], None, NOW)
            .unwrap();
        if let Some(outcome) = &plan.drop_without_data
            && plan.wanted[0].iter().all(|wanted| !wanted)
        {
            return outcome.clone();
        }
        let read = targets
            .iter()
            .zip(&plan.wanted[0])
            .map(|(target, wanted)| {
                let data = offered.iter().find(|(t, _)| t == target).unwrap().1;
                let content = if *wanted {
                    Content::Data(data.to_vec())
                } else {
                    Content::Unread
                };
                (target.clone(), content)
            })
            .collect();
        engine.ingest(snapshot(read, None, NOW)).unwrap().outcome
    }

    fn previews(engine: &SupercyEngine) -> Vec<String> {
        engine
            .list(None, 0, 10)
            .unwrap()
            .into_iter()
            .map(|item| item.preview)
            .collect()
    }

    #[test]
    fn meta_targets_and_repeats_are_left_out() {
        let targets = listed(names(&[
            "TARGETS",
            "UTF8_STRING",
            "TIMESTAMP",
            "text/plain",
            "UTF8_STRING",
            "",
            "SAVE_TARGETS",
        ]));
        assert_eq!(targets, ["UTF8_STRING", "text/plain"]);
        assert!(is_own(&names(&["UTF8_STRING", OWN_MARKER])));
        assert!(!is_own(&targets));
        assert_eq!(read_limit("image/png"), MAX_IMAGE_BYTES);
        assert_eq!(read_limit("text/html"), MAX_ENTRY_BYTES);
    }

    #[test]
    fn text_from_x11_apps_is_recorded() {
        let (_dir, engine) = engine();
        let outcome = capture(
            &engine,
            &[
                ("TARGETS", b""),
                ("UTF8_STRING", "会议纪要".as_bytes()),
                ("STRING", b"?"),
                ("text/plain", "会议纪要".as_bytes()),
            ],
        );
        assert!(
            matches!(outcome, IngestOutcome::Stored { .. }),
            "{outcome:?}"
        );
        assert_eq!(previews(&engine), ["会议纪要"]);
    }

    #[test]
    fn only_the_targets_the_core_uses_are_read() {
        let (_dir, engine) = engine();
        let targets = names(&["text/html", "text/_moz_htmlinfo", "UTF8_STRING", "STRING"]);
        let plan = engine.capture_plan(vec![targets], None, NOW).unwrap();
        assert_eq!(plan.drop_without_data, None);
        assert_eq!(plan.wanted, [vec![true, false, true, false]]);
    }

    #[test]
    fn a_password_manager_hint_keeps_the_copy_out() {
        let (_dir, engine) = engine();
        let outcome = capture(
            &engine,
            &[
                ("UTF8_STRING", b"demo-password-123"),
                ("x-kde-passwordManagerHint", b"secret"),
            ],
        );
        assert_eq!(
            outcome,
            IngestOutcome::Dropped {
                reason: DropReason::Concealed
            }
        );
        assert!(previews(&engine).is_empty());
        let kept = capture(
            &engine,
            &[
                ("UTF8_STRING", b"not a secret"),
                ("x-kde-passwordManagerHint", b"other"),
            ],
        );
        assert!(matches!(kept, IngestOutcome::Stored { .. }), "{kept:?}");
    }

    #[test]
    fn copied_files_are_recorded_as_file_references() {
        let (_dir, engine) = engine();
        let outcome = capture(
            &engine,
            &[
                ("x-special/gnome-copied-files", b"copy\nfile:///tmp/a.txt"),
                (
                    "text/uri-list",
                    b"file:///tmp/a.txt\r\nfile:///tmp/b%20c.txt\r\n",
                ),
                ("UTF8_STRING", b"/tmp/a.txt"),
            ],
        );
        assert!(
            matches!(outcome, IngestOutcome::Stored { .. }),
            "{outcome:?}"
        );
        let item = &engine.list(None, 0, 1).unwrap()[0];
        assert_eq!(item.kind, cy_ffi::ItemKind::FileRef);
    }

    #[test]
    fn images_are_kept_with_a_thumbnail() {
        let png = image::encode_png(&image::Rgba {
            width: 320,
            height: 160,
            pixels: vec![9; 320 * 160 * 4],
        })
        .unwrap();
        let snapshot = snapshot(
            vec![("image/png".to_owned(), Content::Data(png.clone()))],
            None,
            7,
        );
        assert_eq!(snapshot.entries[0].data.as_deref(), Some(png.as_slice()));
        let thumb = snapshot
            .entries
            .iter()
            .find(|entry| entry.type_id == cy_ffi::thumbnail_type())
            .and_then(|entry| entry.data.as_deref())
            .and_then(image::decode_png)
            .unwrap();
        assert_eq!((thumb.width, thumb.height), (160, 80));
        assert_eq!(snapshot.captured_at_ms, 7);
        let (_dir, engine) = engine();
        let outcome = capture(&engine, &[("image/png", &png)]);
        assert!(
            matches!(outcome, IngestOutcome::Stored { .. }),
            "{outcome:?}"
        );
    }

    #[test]
    fn large_and_unread_targets_are_passed_by_name() {
        let snapshot = snapshot(
            vec![
                ("image/png".to_owned(), Content::TooLarge(90_000_000)),
                ("application/x-private".to_owned(), Content::Unread),
            ],
            None,
            0,
        );
        assert_eq!(snapshot.entries.len(), 2, "no thumbnail without data");
        assert_eq!(
            (snapshot.entries[0].data.as_ref(), snapshot.entries[0].size),
            (None, 90_000_000)
        );
    }

    #[test]
    fn utf16_text_and_trailing_nuls_become_plain_utf8() {
        let mut le = vec![0xFF, 0xFE];
        le.extend("<b>示例</b>".encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(utf8_text(le), "<b>示例</b>".as_bytes());
        let mut be = vec![0xFE, 0xFF];
        be.extend("ok".encode_utf16().flat_map(u16::to_be_bytes));
        assert_eq!(utf8_text(be), b"ok");
        assert_eq!(utf8_text(b"text\0\0".to_vec()), b"text");
        assert_eq!(utf8_text(Vec::new()), b"");
    }

    #[test]
    fn the_window_class_names_the_source_app() {
        let app = source_app(b"gnome-terminal-server\0Gnome-terminal\0").unwrap();
        assert_eq!(app.bundle_id, "Gnome-terminal");
        assert_eq!(app.name, "Gnome-terminal");
        assert_eq!(source_app(b"xterm\0").unwrap().name, "xterm");
        assert_eq!(source_app(b""), None);
        assert_eq!(source_app(b"\0\0"), None);
    }
}
