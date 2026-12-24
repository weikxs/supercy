//! Exporting pinned items to a file and importing them into another history. Real SQLite in
//! temporary directories, in-memory keystores.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers fail loudly, like the tests themselves"
)]

use std::path::Path;

use cy_engine::{Engine, EngineError, IngestOutcome, PinsImport};
use cy_model::{ClipEntry, ClipboardSnapshot, ItemId, SourceApp};
use cy_platform::MemoryKeyStore;
use tempfile::TempDir;

mod sync_support;

const T0: u64 = 1_700_000_000_000;

struct Fixture {
    dir: TempDir,
    keys: MemoryKeyStore,
}

impl Fixture {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            keys: MemoryKeyStore::new(),
        }
    }

    fn open(&self) -> Engine {
        Engine::open(self.dir.path(), &self.keys, T0).unwrap()
    }
}

fn copy(engine: &mut Engine, uti: &str, data: &str, at: u64) -> ItemId {
    let snapshot = ClipboardSnapshot {
        entries: vec![ClipEntry::with_data(uti, data.as_bytes().to_vec())],
        front_app: Some(SourceApp {
            bundle_id: "com.example.editor".into(),
            name: "Demo Editor".into(),
        }),
        captured_at_ms: at,
    };
    match engine.ingest(&snapshot).unwrap().outcome {
        IngestOutcome::Stored { id, .. } | IngestOutcome::Updated { id } => id,
        other => panic!("expected the copy to be kept, got {other:?}"),
    }
}

fn text(engine: &mut Engine, value: &str, at: u64) -> ItemId {
    copy(engine, "public.utf8-plain-text", value, at)
}

/// Previews and letter keys of the pinned items, in list order.
fn pins(engine: &Engine) -> Vec<(String, Option<char>)> {
    engine
        .list(None, 0, 100)
        .into_iter()
        .filter(|s| s.pinned)
        .map(|s| (s.preview, s.pin_key))
        .collect()
}

fn contains(path: &Path, needle: &str) -> bool {
    String::from_utf8_lossy(&std::fs::read(path).unwrap()).contains(needle)
}

#[test]
fn pinned_items_move_to_another_history_in_order_with_their_keys() {
    let source = Fixture::new();
    let mut engine = source.open();
    let reply = text(&mut engine, "Thanks, I will get back to you today.", T0);
    let link = copy(
        &mut engine,
        "public.url",
        "https://example.com/demo",
        T0 + 1,
    );
    let address = text(&mut engine, "示例地址 1 号", T0 + 2);
    text(&mut engine, "not pinned, never exported", T0 + 3);
    for (n, id) in [address, reply, link].into_iter().enumerate() {
        engine.set_pinned(id, true, T0 + 10 + n as u64).unwrap();
    }
    engine.set_pin_key(link, Some('q')).unwrap();
    let file = source.dir.path().join("pins.json");

    assert_eq!(engine.export_pins(&file).unwrap(), 3);
    assert!(!contains(&file, "never exported"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    let target = Fixture::new();
    let mut other = target.open();
    text(&mut other, "already here", T0);
    let report = other.import_pins(&file, T0 + 100).unwrap();

    assert_eq!(
        report,
        PinsImport {
            added: 3,
            pinned_existing: 0,
            already_pinned: 0,
            skipped: 0,
        }
    );
    assert_eq!(pins(&other), pins(&engine));
    assert_eq!(
        pins(&other),
        vec![
            ("示例地址 1 号".to_owned(), Some('a')),
            (
                "Thanks, I will get back to you today.".to_owned(),
                Some('b')
            ),
            ("https://example.com/demo".to_owned(), Some('q')),
        ]
    );
}

#[test]
fn importing_again_adds_nothing_and_pins_matching_items() {
    let fixture = Fixture::new();
    let mut engine = fixture.open();
    let pinned = text(&mut engine, "demo snippet", T0);
    engine.set_pinned(pinned, true, T0 + 1).unwrap();
    let file = fixture.dir.path().join("pins.json");
    engine.export_pins(&file).unwrap();

    let again = engine.import_pins(&file, T0 + 2).unwrap();
    assert_eq!((again.added, again.already_pinned), (0, 1));

    engine.set_pinned(pinned, false, T0 + 3).unwrap();
    let repinned = engine.import_pins(&file, T0 + 4).unwrap();
    assert_eq!((repinned.added, repinned.pinned_existing), (0, 1));
    assert_eq!(engine.len(), 1);
}

#[test]
fn a_taken_letter_key_is_replaced_by_a_free_one() {
    let source = Fixture::new();
    let mut engine = source.open();
    let id = text(&mut engine, "imported snippet", T0);
    engine.set_pinned(id, true, T0 + 1).unwrap(); // key 'a'
    let file = source.dir.path().join("pins.json");
    engine.export_pins(&file).unwrap();

    let target = Fixture::new();
    let mut other = target.open();
    let local = text(&mut other, "local snippet", T0);
    other.set_pinned(local, true, T0 + 1).unwrap(); // also key 'a'
    other.import_pins(&file, T0 + 2).unwrap();

    assert_eq!(
        pins(&other),
        vec![
            ("local snippet".to_owned(), Some('a')),
            ("imported snippet".to_owned(), Some('b')),
        ]
    );
}

#[test]
fn files_that_are_not_supercy_pins_change_nothing() {
    let fixture = Fixture::new();
    let mut engine = fixture.open();
    text(&mut engine, "demo", T0);
    let write = |name: &str, body: &str| {
        let path = fixture.dir.path().join(name);
        std::fs::write(&path, body).unwrap();
        path
    };
    let cases = [
        write("garbage.json", "not json at all"),
        write(
            "other.json",
            r#"{"format":"something-else","version":1,"items":[]}"#,
        ),
        write(
            "newer.json",
            r#"{"format":"supercy-pins","version":99,"items":[]}"#,
        ),
        write(
            "bad-key.json",
            r#"{"format":"supercy-pins","version":1,"items":[{"key":"7","content":[{"type":"text","text":"x"}]}]}"#,
        ),
        write(
            "bad-image.json",
            r#"{"format":"supercy-pins","version":1,"items":[{"content":[{"type":"image","format":"png","width":1,"height":1,"data":"%%%"}]}]}"#,
        ),
    ];
    for path in &cases {
        assert!(
            matches!(
                engine.import_pins(path, T0 + 1),
                Err(EngineError::InvalidPinsFile)
            ),
            "{} was accepted",
            path.display()
        );
    }
    assert!(matches!(
        engine.import_pins(&fixture.dir.path().join("missing.json"), T0 + 1),
        Err(EngineError::File(_))
    ));
    assert_eq!(engine.len(), 1);
    assert!(pins(&engine).is_empty());
}

#[test]
fn items_without_content_are_skipped() {
    let fixture = Fixture::new();
    let mut engine = fixture.open();
    let path = fixture.dir.path().join("pins.json");
    std::fs::write(
        &path,
        r#"{"format":"supercy-pins","version":1,"items":[
            {"content":[]},
            {"content":[{"type":"text","text":"kept"}]}
        ]}"#,
    )
    .unwrap();

    let report = engine.import_pins(&path, T0).unwrap();

    assert_eq!((report.added, report.skipped), (1, 1));
    assert_eq!(pins(&engine), vec![("kept".to_owned(), Some('a'))]);
}

#[test]
fn entries_above_the_limits_are_skipped() {
    let fixture = Fixture::new();
    let mut engine = fixture.open();
    engine
        .update_settings(cy_engine::Settings {
            max_text_bytes: 1024,
            ..cy_engine::Settings::default()
        })
        .unwrap();
    let long = "x".repeat(2_000);
    let path = fixture.dir.path().join("pins.json");
    let body = format!(
        r#"{{"format":"supercy-pins","version":1,"items":[
            {{"content":[{{"type":"text","text":"{long}"}}]}},
            {{"content":[{{"type":"url","url":"https://example.com/{long}"}}]}},
            {{"content":[{{"type":"image","format":"png","width":1,"height":1,"data":"AAAA"}}]}},
            {{"content":[{{"type":"files","names":[]}}]}},
            {{"content":[{{"type":"text","text":"kept"}}]}}
        ]}}"#
    );
    std::fs::write(&path, body).unwrap();

    let report = engine.import_pins(&path, T0).unwrap();

    assert_eq!((report.added, report.skipped), (1, 4));
    assert_eq!(pins(&engine), vec![("kept".to_owned(), Some('a'))]);
}

#[test]
fn an_unreadable_row_with_the_same_content_is_replaced_not_fatal() {
    let fixture = Fixture::new();
    let mut engine = fixture.open();
    let id = text(&mut engine, "demo snippet", T0);
    text(&mut engine, "other", T0 + 1);
    engine.set_pinned(id, true, T0 + 2).unwrap();
    let file = fixture.dir.path().join("pins.json");
    engine.export_pins(&file).unwrap();
    drop(engine);

    let database = fixture.dir.path().join(cy_store::DATABASE_FILE);
    let raw = rusqlite::Connection::open(database).unwrap();
    // A damaged row: its body and its list summary.
    for column in ["body", "summary"] {
        let mut sealed: Vec<u8> = raw
            .query_row(
                &format!("SELECT {column} FROM items WHERE id = ?1"),
                [id.as_bytes().as_slice()],
                |r| r.get(0),
            )
            .unwrap();
        sealed[30] ^= 1;
        raw.execute(
            &format!("UPDATE items SET {column} = ?1 WHERE id = ?2"),
            rusqlite::params![sealed, id.as_bytes().as_slice()],
        )
        .unwrap();
    }
    drop(raw);

    let mut engine = fixture.open();
    assert_eq!(engine.unreadable(), 1);
    let report = engine.import_pins(&file, T0 + 10).unwrap();

    assert_eq!((report.added, report.skipped), (1, 0));
    assert_eq!(pins(&engine), vec![("demo snippet".to_owned(), Some('a'))]);
    assert_eq!(engine.len(), 2);
}

/// Writes a version 2 pins file with `items` (JSON entries) and returns its path.
fn pins_file(fixture: &Fixture, items: &str) -> std::path::PathBuf {
    let path = fixture.dir.path().join("pins.json");
    let body = format!(r#"{{"format":"supercy-pins","version":2,"items":[{items}]}}"#);
    std::fs::write(&path, body).unwrap();
    path
}

/// When the pinned item with `preview` expires, if it is sensitive.
fn sensitive_until(engine: &Engine, preview: &str) -> Option<u64> {
    engine
        .list(None, 0, 100)
        .into_iter()
        .find(|s| s.preview == preview)
        .unwrap()
        .sensitive_until_ms
}

#[test]
fn imported_content_that_looks_or_was_sensitive_is_stored_sensitive() {
    let fixture = Fixture::new();
    let mut engine = fixture.open();
    // Built from parts, so no token-like string is written in the source.
    let token = ["gh", "p_", &"Ab1".repeat(12)].concat();
    let path = pins_file(
        &fixture,
        &format!(
            r#"{{"content":[{{"type":"text","text":"GITHUB_TOKEN={token}"}}]}},
            {{"sensitive":"CardNumber","content":[{{"type":"text","text":"plain words"}}]}},
            {{"content":[{{"type":"text","text":"ordinary note"}}]}}"#
        ),
    );

    let report = engine.import_pins(&path, T0).unwrap();

    assert_eq!(report.added, 3);
    assert!(sensitive_until(&engine, &format!("GITHUB_TOKEN={token}")).is_some());
    assert!(sensitive_until(&engine, "plain words").is_some());
    assert_eq!(sensitive_until(&engine, "ordinary note"), None);
}

#[test]
fn sensitive_pins_keep_their_reason_in_the_file() {
    let source = Fixture::new();
    let mut engine = source.open();
    let token = ["gh", "p_", &"Ab1".repeat(12)].concat();
    let id = text(&mut engine, &token, T0);
    engine.set_pinned(id, true, T0 + 1).unwrap();
    let file = source.dir.path().join("pins.json");
    engine.export_pins(&file).unwrap();

    assert!(contains(&file, "AccessToken"));
    let target = Fixture::new();
    let mut other = target.open();
    other.import_pins(&file, T0 + 2).unwrap();
    assert!(sensitive_until(&other, &token).is_some());
}

#[test]
fn imported_content_matching_an_ignore_pattern_is_skipped() {
    let fixture = Fixture::new();
    let mut engine = fixture.open();
    engine
        .update_settings(cy_engine::Settings {
            ignore_patterns: vec!["^otp".into()],
            ..cy_engine::Settings::default()
        })
        .unwrap();
    let path = pins_file(
        &fixture,
        r#"{"content":[{"type":"text","text":"OTP 123456"}]},
           {"content":[{"type":"text","text":"kept"}]}"#,
    );

    let report = engine.import_pins(&path, T0).unwrap();

    assert_eq!((report.added, report.skipped), (1, 1));
    assert_eq!(pins(&engine), vec![("kept".to_owned(), Some('a'))]);
}

#[test]
fn an_existing_item_pinned_by_an_import_takes_the_files_letter_when_free() {
    let fixture = Fixture::new();
    let mut engine = fixture.open();
    text(&mut engine, "demo snippet", T0);
    let path = pins_file(
        &fixture,
        r#"{"key":"q","content":[{"type":"text","text":"demo snippet"}]}"#,
    );

    let report = engine.import_pins(&path, T0 + 1).unwrap();

    assert_eq!(report.pinned_existing, 1);
    assert_eq!(pins(&engine), vec![("demo snippet".to_owned(), Some('q'))]);
}

#[test]
fn version_1_files_are_still_read_and_too_many_entries_are_refused() {
    let fixture = Fixture::new();
    let mut engine = fixture.open();
    let old = fixture.dir.path().join("old.json");
    std::fs::write(
        &old,
        r#"{"format":"supercy-pins","version":1,"items":[{"content":[{"type":"text","text":"old"}]}]}"#,
    )
    .unwrap();
    let many = vec![r#"{"content":[]}"#; 10_001].join(",");
    let path = pins_file(&fixture, &many);

    assert_eq!(engine.import_pins(&old, T0).unwrap().added, 1);
    assert!(matches!(
        engine.import_pins(&path, T0 + 1),
        Err(EngineError::InvalidPinsFile)
    ));
}

#[test]
fn importing_a_soft_deleted_item_shows_it_again_for_good() {
    let mut devices = sync_support::devices(1, T0);
    let device = &mut devices[0];
    let id = sync_support::copied(&mut device.engine, "demo snippet", T0);
    device.engine.set_pinned(id, true, T0 + 1).unwrap();
    let file = device.dir.path().join("pins.json");
    device.engine.export_pins(&file).unwrap();
    device.engine.delete(id, T0 + 2).unwrap();
    assert!(pins(&device.engine).is_empty());

    let report = device.engine.import_pins(&file, T0 + 3).unwrap();

    assert_eq!((report.added, report.pinned_existing), (0, 1));
    assert_eq!(
        pins(&device.engine),
        vec![("demo snippet".to_owned(), Some('a'))]
    );
    device.reopen(T0 + 4);
    assert_eq!(
        pins(&device.engine),
        vec![("demo snippet".to_owned(), Some('a'))]
    );
}
