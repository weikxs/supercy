//! The preview pane's text: the start of an item's first textual form, cut between characters,
//! the same text the shells cut from the full payload.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers fail loudly, like the tests themselves"
)]

use cy_engine::{Engine, EngineError, IngestOutcome};
use cy_model::{ClipEntry, ClipboardSnapshot, ItemId, Representation, SourceApp};
use cy_platform::MemoryKeyStore;
use tempfile::TempDir;

const T0: u64 = 1_700_000_000_000;

fn engine() -> (TempDir, Engine) {
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::open(dir.path(), &MemoryKeyStore::new(), T0).unwrap();
    (dir, engine)
}

fn stored(engine: &mut Engine, entries: Vec<ClipEntry>, at: u64) -> ItemId {
    let snapshot = ClipboardSnapshot {
        entries,
        front_app: Some(SourceApp {
            bundle_id: "com.example.editor".into(),
            name: "Demo Editor".into(),
        }),
        captured_at_ms: at,
    };
    match engine.ingest(&snapshot).unwrap().outcome {
        IngestOutcome::Stored { id, .. } => id,
        other => panic!("expected Stored, got {other:?}"),
    }
}

fn text(value: &str) -> ClipEntry {
    ClipEntry::with_data("public.utf8-plain-text", value.as_bytes().to_vec())
}

fn png() -> ClipEntry {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&[0, 0, 0, 40, 0, 0, 0, 30]);
    ClipEntry::with_data("public.png", png)
}

/// What the shells computed from the whole payload: the first textual form, images skipped,
/// file lists left to them.
fn from_payload(engine: &Engine, id: ItemId, max_chars: usize) -> Option<String> {
    let payload = engine.payload(id).unwrap();
    let text = match payload
        .iter()
        .find(|rep| !matches!(rep, Representation::Image { .. }))?
    {
        Representation::PlainText(text) | Representation::RichText { plain: text, .. } => {
            text.expose().to_owned()
        }
        Representation::Url { url, .. } => url.expose().to_owned(),
        _ => return None,
    };
    Some(text.chars().take(max_chars).collect())
}

fn assert_same_as_payload(engine: &Engine, id: ItemId) {
    for max_chars in [0, 1, 2, 3, 4, 5, 9, 10, 11, 100, 4_000] {
        assert_eq!(
            engine.preview_text(id, max_chars).unwrap(),
            from_payload(engine, id, max_chars),
            "at {max_chars} characters"
        );
    }
}

#[test]
fn plain_text_is_cut_between_characters() {
    let (_dir, mut engine) = engine();
    let id = stored(&mut engine, vec![text("first line\r\nsecond line")], T0);

    assert_eq!(
        engine.preview_text(id, 100).unwrap().as_deref(),
        Some("first line\r\nsecond line")
    );
    assert_eq!(
        engine.preview_text(id, 5).unwrap().as_deref(),
        Some("first")
    );
    assert_eq!(
        engine.preview_text(id, 12).unwrap().as_deref(),
        Some("first line\r\n")
    );
    assert_eq!(engine.preview_text(id, 0).unwrap().as_deref(), Some(""));
    assert_same_as_payload(&engine, id);
}

#[test]
fn chinese_and_emoji_are_cut_between_characters() {
    let (_dir, mut engine) = engine();
    let cjk = stored(&mut engine, vec![text("会议纪要：下周一发布")], T0);
    let emoji = stored(&mut engine, vec![text("👍🏽 好的 👨‍👩‍👧")], T0 + 1);

    assert_eq!(
        engine.preview_text(cjk, 4).unwrap().as_deref(),
        Some("会议纪要")
    );
    assert_eq!(
        engine.preview_text(cjk, 10).unwrap().as_deref(),
        Some("会议纪要：下周一发布")
    );
    assert_eq!(
        engine.preview_text(emoji, 1).unwrap().as_deref(),
        Some("👍")
    );
    assert_eq!(
        engine.preview_text(emoji, 2).unwrap().as_deref(),
        Some("👍🏽")
    );
    assert_same_as_payload(&engine, cjk);
    assert_same_as_payload(&engine, emoji);
}

#[test]
fn rich_text_previews_its_plain_form() {
    let (_dir, mut engine) = engine();
    let id = stored(
        &mut engine,
        vec![
            text("Demo report"),
            ClipEntry::with_data("public.html", b"<b>Demo</b> report".to_vec()),
        ],
        T0,
    );

    assert!(matches!(
        engine.payload(id).unwrap()[0],
        Representation::RichText { .. }
    ));
    assert_eq!(engine.preview_text(id, 4).unwrap().as_deref(), Some("Demo"));
    assert_same_as_payload(&engine, id);
}

#[test]
fn a_link_previews_its_url() {
    let (_dir, mut engine) = engine();
    let id = stored(&mut engine, vec![text("https://example.com/docs")], T0);

    assert_eq!(
        engine.preview_text(id, 100).unwrap().as_deref(),
        Some("https://example.com/docs")
    );
    assert_eq!(
        engine.preview_text(id, 8).unwrap().as_deref(),
        Some("https://")
    );
    assert_same_as_payload(&engine, id);
}

#[test]
fn images_are_skipped_for_the_text_next_to_them() {
    let (_dir, mut engine) = engine();
    let both = stored(&mut engine, vec![png(), text("caption")], T0);
    let image = stored(&mut engine, vec![png()], T0 + 1);

    assert_eq!(engine.preview_text(image, 100).unwrap(), None);
    assert_same_as_payload(&engine, both);
    assert_same_as_payload(&engine, image);
}

#[test]
fn file_lists_are_left_to_the_shells() {
    let (_dir, mut engine) = engine();
    let id = stored(
        &mut engine,
        vec![ClipEntry::with_data(
            "public.file-url",
            b"file:///tmp/supercy-test/Demo%20Report.pdf".to_vec(),
        )],
        T0,
    );

    assert_eq!(engine.preview_text(id, 100).unwrap(), None);
}

#[test]
fn an_unknown_item_is_not_found() {
    let (_dir, engine) = engine();

    assert!(matches!(
        engine.preview_text(ItemId::from_bytes([9; 16]), 10),
        Err(EngineError::NotFound)
    ));
}
