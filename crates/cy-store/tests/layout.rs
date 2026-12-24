//! The schema 8 layout: small columns before the body, thumbnails and annotation sources in
//! their own tables, sealed list entries read without the body, and the migration from older
//! versions keeping every value.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers fail loudly, like the tests themselves"
)]

use std::path::Path;

use cy_model::{
    DeviceTag, Fingerprint, Hlc, ImageFormat, Item, ItemId, Representation, SecretBytes,
    SecretString, SensitiveReason, Sensitivity, SourceApp,
};
use cy_platform::MemoryKeyStore;
use cy_store::{
    DATABASE_FILE, HiddenRow, Limits, ListEntry, SCHEMA_VERSION, Store, StoreError, SyncRow,
    SyncWrite,
};
use tempfile::TempDir;

mod common;

const DEVICE: DeviceTag = DeviceTag([4; 8]);
const PEER: [u8; 32] = [0x6b; 32];
const ROOMY: Limits = Limits {
    max_items: 10_000,
    max_image_total_bytes: u64::MAX,
};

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

    fn open(&self) -> Store {
        Store::open(self.dir.path(), &self.keys).unwrap()
    }

    fn database(&self) -> std::path::PathBuf {
        self.dir.path().join(DATABASE_FILE)
    }

    fn raw(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.database()).unwrap()
    }

    fn version(&self) -> i64 {
        self.raw()
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap()
    }
}

fn item(store: &Store, n: u64, reps: Vec<Representation>) -> Item {
    let mut id = [0u8; 16];
    id[..8].copy_from_slice(&n.to_be_bytes());
    Item {
        id: ItemId::from_bytes(id),
        fingerprint: Fingerprint::of(store.fingerprint_key(), &reps).unwrap(),
        reps,
        source: Some(SourceApp {
            bundle_id: "com.example.editor".into(),
            name: "Demo Editor".into(),
        }),
        origin: DEVICE,
        first_copied_ms: 1_000 + n,
        last_used: Hlc::new(1_000 + n, 0, DEVICE),
        pinned: false,
        pinned_at: None,
        sensitivity: Sensitivity::Normal,
        truncated: false,
        copy_count: 1,
        pin_key: None,
    }
}

fn text(value: &str) -> Vec<Representation> {
    vec![Representation::PlainText(SecretString::from(value))]
}

fn image(size: usize, seed: u8) -> Vec<Representation> {
    vec![Representation::Image {
        format: ImageFormat::Png,
        width: 30,
        height: 20,
        bytes: SecretBytes::new(vec![seed; size]),
    }]
}

fn entries(store: &Store) -> Vec<Result<ListEntry, ItemId>> {
    let mut out = Vec::new();
    store.for_each_entry(|read| out.push(read)).unwrap();
    out
}

fn files_contain(dir: &Path, needle: &[u8]) -> bool {
    std::fs::read_dir(dir).unwrap().any(|entry| {
        let bytes = std::fs::read(entry.unwrap().path()).unwrap();
        bytes.windows(needle.len()).any(|window| window == needle)
    })
}

/// An item with its thumbnail and annotation source, opened.
type SideValues = (ItemId, Option<Vec<u8>>, Option<Vec<u8>>);

/// Everything readable about the history, through the public interface.
#[derive(Debug, PartialEq)]
struct Snapshot {
    items: Vec<Item>,
    unreadable: Vec<ItemId>,
    entries: Vec<Result<ListEntry, ItemId>>,
    sync_rows: Vec<SyncRow>,
    hidden: Vec<HiddenRow>,
    side: Vec<SideValues>,
    next_expiry: Option<u64>,
}

fn snapshot(store: &Store) -> Snapshot {
    let report = store.load().unwrap();
    let mut sync_rows = store.sync_rows().unwrap();
    sync_rows.sort_by_key(|row| row.id);
    let side = sync_rows
        .iter()
        .map(|row| {
            let thumb = store.thumbnail(row.id).unwrap();
            let annotation = store.annotation(row.id).unwrap();
            (
                row.id,
                thumb.map(|t| t.expose().to_vec()),
                annotation.map(|a| a.expose().to_vec()),
            )
        })
        .collect();
    Snapshot {
        items: report.items,
        unreadable: report.unreadable,
        entries: entries(store),
        sync_rows,
        hidden: store.hidden_rows().unwrap(),
        side,
        next_expiry: store.next_expiry().unwrap(),
    }
}

/// A history with every kind of row: texts, images with thumbnails and annotation sources,
/// pinned items with letter keys, a sensitive item, synced items from another device, stamps,
/// a never-sync item and a soft-deleted item.
fn fill(store: &mut Store) -> Vec<Item> {
    let pinned = Item {
        pinned: true,
        pinned_at: Some(Hlc::new(1_500, 0, DEVICE)),
        pin_key: Some('c'),
        ..item(store, 1, text("pinned with a key"))
    };
    let sensitive = Item {
        sensitivity: Sensitivity::Sensitive {
            expires_at_ms: 90_000,
            reason: SensitiveReason::AccessToken,
        },
        ..item(store, 2, text("sensitive token"))
    };
    let photo = item(store, 3, image(200_000, 9));
    let edited = item(store, 4, image(5_000, 8));
    let remote = Item {
        copy_count: 3,
        truncated: true,
        ..item(store, 5, text("from another device"))
    };
    let hidden = item(store, 6, text("soft-deleted"));
    let files = item(
        store,
        7,
        vec![Representation::FileRef {
            names: vec!["file:///tmp/supercy-test/Demo%20File.txt".into()],
        }],
    );
    let all = vec![pinned, sensitive, photo, edited, remote, hidden, files];
    for it in &all {
        store.save(it, &ROOMY).unwrap();
    }
    store.set_thumbnail(all[2].id, b"photo thumbnail").unwrap();
    store.set_thumbnail(all[3].id, b"edited thumbnail").unwrap();
    store
        .save_annotation(all[3].id, b"annotation source")
        .unwrap();
    let writes = vec![
        SyncWrite::Created {
            id: all[4].id,
            never_sync: false,
            author: Some(PEER),
        },
        SyncWrite::Stamps {
            id: all[4].id,
            deleted_at: Some(Hlc::new(1_700, 1, DEVICE)),
            pin_at: Some(Hlc::new(1_600, 2, DEVICE)),
        },
        SyncWrite::NeverSync(all[1].id),
        SyncWrite::Hide {
            id: all[5].id,
            until_ms: 70_000,
            by: Some(PEER),
        },
    ];
    store.apply_sync(writes, None).unwrap();
    all
}

#[test]
fn a_version_7_history_is_rebuilt_and_keeps_every_value() {
    let fixture = Fixture::new();
    let mut store = fixture.open();
    let saved = fill(&mut store);
    let before = snapshot(&store);
    drop(store);
    common::undo_to(&fixture.database(), 7);
    assert_eq!(fixture.version(), 7);
    let sealed_thumb: Vec<u8> = fixture
        .raw()
        .query_row(
            "SELECT thumb FROM items WHERE id = ?1",
            [saved[2].id.as_bytes().as_slice()],
            |r| r.get(0),
        )
        .unwrap();

    let store = fixture.open();
    let after = snapshot(&store);
    drop(store);

    assert_eq!(after, before);
    assert_eq!(after.items.len(), saved.len() - 1);
    assert!(after.entries.iter().all(Result::is_ok));
    assert_eq!(fixture.version(), SCHEMA_VERSION);
    let moved: Vec<u8> = fixture
        .raw()
        .query_row(
            "SELECT sealed FROM item_thumbs WHERE id = ?1",
            [saved[2].id.as_bytes().as_slice()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(moved, sealed_thumb, "sealed values move as they are");
}

#[test]
fn versions_6_and_5_reach_the_new_layout_too() {
    for version in [6, 5] {
        let fixture = Fixture::new();
        let mut store = fixture.open();
        let photo = item(&store, 1, image(3_000, 2));
        let note = item(&store, 2, text("from an older version"));
        store.save(&photo, &ROOMY).unwrap();
        store.save(&note, &ROOMY).unwrap();
        store.set_thumbnail(photo.id, b"thumbnail").unwrap();
        let listed = entries(&store);
        drop(store);
        common::undo_to(&fixture.database(), version);
        assert_eq!(fixture.version(), version);

        let store = fixture.open();

        assert_eq!(entries(&store), listed, "from version {version}");
        assert_eq!(store.load().unwrap().items, vec![note, photo.clone()]);
        assert_eq!(
            store.thumbnail(photo.id).unwrap().unwrap().expose(),
            b"thumbnail".as_slice()
        );
        drop(store);
        assert_eq!(fixture.version(), SCHEMA_VERSION);
    }
}

#[test]
fn a_row_whose_body_cannot_be_read_stays_unreadable_after_the_rebuild() {
    let fixture = Fixture::new();
    let mut store = fixture.open();
    let good = item(&store, 1, text("good"));
    let bad = item(&store, 2, text("bad"));
    store.save(&good, &ROOMY).unwrap();
    store.save(&bad, &ROOMY).unwrap();
    drop(store);
    common::undo_to(&fixture.database(), 7);
    fixture
        .raw()
        .execute(
            "UPDATE items SET body = zeroblob(64) WHERE id = ?1",
            [bad.id.as_bytes().as_slice()],
        )
        .unwrap();

    let store = fixture.open();

    let listed = entries(&store);
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0], Err(bad.id));
    assert_eq!(listed[1].as_ref().map(|e| e.id), Ok(good.id));
    assert_eq!(store.load().unwrap().unreadable, vec![bad.id]);
}

#[test]
fn the_body_comes_last_and_the_side_tables_go_with_their_item() {
    let fixture = Fixture::new();
    drop(fixture.open());
    let raw = fixture.raw();
    let mut statement = raw
        .prepare("SELECT name FROM pragma_table_info('items')")
        .unwrap();
    let columns: Vec<String> = statement
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(columns[columns.len() - 2..], ["summary", "body"]);
    assert!(!columns.iter().any(|c| c == "thumb" || c == "annotation"));
    let mut statement = raw
        .prepare("SELECT name FROM sqlite_master WHERE tbl_name = 'items' ORDER BY name")
        .unwrap();
    let names: Vec<String> = statement
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    for name in [
        "items_expiry",
        "items_fingerprint",
        "items_hidden",
        "items_kept",
        "items_kept_images",
        "items_order",
        "items_pin_key",
        "items_side_rows",
    ] {
        assert!(names.iter().any(|n| n == name), "{name} is missing");
    }
}

#[test]
fn list_entries_are_the_items_without_their_bodies() {
    let fixture = Fixture::new();
    let mut store = fixture.open();
    let saved = fill(&mut store);

    let report = store.load().unwrap();
    let listed: Vec<ListEntry> = entries(&store).into_iter().map(Result::unwrap).collect();

    assert_eq!(
        listed.iter().map(|e| e.id).collect::<Vec<_>>(),
        report.items.iter().map(|i| i.id).collect::<Vec<_>>()
    );
    for (entry, it) in listed.iter().zip(&report.items) {
        assert_eq!(entry.kind, it.kind());
        assert_eq!(entry.pinned, it.pinned);
        assert_eq!(entry.pin_key, it.pin_key);
        assert_eq!(entry.pinned_at, it.pinned_at);
        assert_eq!(entry.last_used, it.last_used);
        assert_eq!(entry.first_copied_ms, it.first_copied_ms);
        assert_eq!(entry.copy_count, it.copy_count);
        assert_eq!(entry.size_bytes, it.size() as u64);
        assert_eq!(entry.truncated, it.truncated);
        assert_eq!(entry.source, it.source);
        assert_eq!(entry.image_size, cy_model::image_size(&it.reps));
        assert_eq!(entry.preview, cy_model::preview_text(&it.reps));
        let text = it
            .primary()
            .map(|rep| rep.search_text())
            .unwrap_or_default();
        assert_eq!(
            entry.search_text.expose(),
            cy_search::index_input(&text).as_str()
        );
    }
    let sensitive = listed.iter().find(|e| e.id == saved[1].id).unwrap();
    assert_eq!(sensitive.sensitive_until_ms, Some(90_000));
    assert_eq!(
        listed
            .iter()
            .find(|e| e.id == saved[2].id)
            .unwrap()
            .image_size,
        Some((30, 20))
    );
    drop(store);
    assert!(!files_contain(fixture.dir.path(), b"pinned with a key"));
}

#[test]
fn a_damaged_missing_or_moved_summary_makes_the_row_unreadable() {
    let damages = [
        "UPDATE items SET summary = NULL WHERE id = ?1",
        "UPDATE items SET summary = zeroblob(40) WHERE id = ?1",
        "UPDATE items SET summary = (SELECT summary FROM items WHERE id <> ?1) WHERE id = ?1",
        "UPDATE items SET expires_at = 5 WHERE id = ?1",
        "UPDATE items SET kind = 99 WHERE id = ?1",
        "UPDATE items SET origin = x'00' WHERE id = ?1",
    ];
    for damage in damages {
        let fixture = Fixture::new();
        let mut store = fixture.open();
        let good = item(&store, 1, text("good"));
        let bad = item(&store, 2, text("bad"));
        store.save(&good, &ROOMY).unwrap();
        store.save(&bad, &ROOMY).unwrap();
        drop(store);
        fixture
            .raw()
            .execute(damage, [bad.id.as_bytes().as_slice()])
            .unwrap();

        let store = fixture.open();

        let listed = entries(&store);
        assert_eq!(listed[0], Err(bad.id), "{damage}");
        assert_eq!(listed[1].as_ref().map(|e| e.id), Ok(good.id), "{damage}");
    }
}

#[test]
fn a_row_with_a_damaged_id_is_skipped_and_the_others_are_still_listed() {
    let fixture = Fixture::new();
    let mut store = fixture.open();
    let good = item(&store, 1, text("good"));
    let bad = item(&store, 2, text("bad"));
    store.save(&good, &ROOMY).unwrap();
    store.save(&bad, &ROOMY).unwrap();
    drop(store);
    fixture
        .raw()
        .execute(
            "UPDATE items SET id = x'0102' WHERE id = ?1",
            [bad.id.as_bytes().as_slice()],
        )
        .unwrap();

    let store = fixture.open();

    let listed = entries(&store);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].as_ref().map(|e| e.id), Ok(good.id));
}

#[test]
fn thumbnails_and_annotations_leave_no_ciphertext_when_their_item_goes() {
    type Remove = fn(&mut Store, ItemId);
    let ways: [(&str, Remove); 4] = [
        ("delete", |store, id| assert!(store.delete(id).unwrap())),
        ("eviction", |store, id| {
            let limits = Limits {
                max_image_total_bytes: 5_000,
                ..Limits::default()
            };
            let newer = item(store, 99, image(4_096, 0x11));
            assert_eq!(store.save(&newer, &limits).unwrap(), vec![id]);
        }),
        ("expiry", |store, id| {
            assert_eq!(store.expire(10_000).unwrap(), vec![id]);
        }),
        ("clear", |store, _| {
            assert_eq!(store.clear(false).unwrap(), 1);
        }),
    ];
    for (way, remove) in ways {
        let fixture = Fixture::new();
        let mut store = fixture.open();
        let victim = Item {
            sensitivity: Sensitivity::Sensitive {
                expires_at_ms: 5_000,
                reason: SensitiveReason::HighEntropy,
            },
            ..item(&store, 1, image(4_096, 0xa7))
        };
        store.save(&victim, &Limits::default()).unwrap();
        store.set_thumbnail(victim.id, &[0x5c; 512]).unwrap();
        store.save_annotation(victim.id, &[0x3d; 512]).unwrap();
        drop(store);
        let raw = fixture.raw();
        let sealed = |table: &str| -> Vec<u8> {
            raw.query_row(
                &format!("SELECT sealed FROM {table} WHERE id = ?1"),
                [victim.id.as_bytes().as_slice()],
                |r| r.get(0),
            )
            .unwrap()
        };
        let thumb = sealed("item_thumbs");
        let annotation = sealed("item_annotations");
        drop(raw);
        let mut store = fixture.open();

        remove(&mut store, victim.id);

        assert_eq!(store.thumbnail(victim.id).unwrap(), None, "{way}");
        assert_eq!(store.annotation(victim.id).unwrap(), None, "{way}");
        // Checked while the store is still open: closing would checkpoint and hide a leftover.
        assert!(
            !files_contain(fixture.dir.path(), &thumb[24..88]),
            "{way} left the thumbnail behind"
        );
        assert!(
            !files_contain(fixture.dir.path(), &annotation[24..88]),
            "{way} left the annotation behind"
        );
    }
}

#[test]
fn a_newer_history_is_still_refused() {
    let fixture = Fixture::new();
    drop(fixture.open());
    fixture
        .raw()
        .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
        .unwrap();

    assert!(matches!(
        Store::open(fixture.dir.path(), &fixture.keys),
        Err(StoreError::TooNew { found, .. }) if found == SCHEMA_VERSION + 1
    ));
}
