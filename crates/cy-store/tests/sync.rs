//! The sync side of the store (schema 6): sync columns, soft deletes, sealed records, writes in
//! one transaction, evicted items remembered, and the migration from version 5.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers fail loudly, like the tests themselves"
)]

use std::path::Path;

use cy_model::{
    DeviceTag, Fingerprint, Hlc, ImageFormat, Item, ItemId, Representation, SecretBytes,
    SecretString, Sensitivity,
};
use cy_platform::MemoryKeyStore;
use cy_store::{
    DATABASE_FILE, Enforce, Evicted, Limits, Record, SCHEMA_VERSION, Space, Store, StoreError,
    SyncWrite,
};
use tempfile::TempDir;

mod common;

const DEVICE: DeviceTag = DeviceTag([3; 8]);
const PEER: [u8; 32] = [0x5a; 32];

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
}

fn id(n: u8) -> ItemId {
    ItemId::from_bytes([n; 16])
}

fn item(store: &Store, n: u8, text: &str) -> Item {
    let reps = vec![Representation::PlainText(SecretString::from(text))];
    Item {
        id: id(n),
        fingerprint: Fingerprint::of(store.fingerprint_key(), &reps).unwrap(),
        reps,
        source: None,
        origin: DEVICE,
        first_copied_ms: 1_000,
        last_used: Hlc::new(1_000 + u64::from(n), 0, DEVICE),
        pinned: false,
        pinned_at: None,
        sensitivity: Sensitivity::Normal,
        truncated: false,
        copy_count: 1,
        pin_key: None,
    }
}

fn record(space: Space, key: &[u8], value: &[u8]) -> Record {
    Record {
        space,
        key: key.to_vec(),
        link: None,
        until_ms: None,
        value: SecretBytes::new(value.to_vec()),
    }
}

fn files_contain(dir: &Path, needle: &[u8]) -> bool {
    std::fs::read_dir(dir).unwrap().any(|entry| {
        let bytes = std::fs::read(entry.unwrap().path()).unwrap();
        bytes.windows(needle.len()).any(|window| window == needle)
    })
}

fn save(store: &mut Store, item: &Item) {
    store.save(item, &Limits::default()).unwrap();
}

#[test]
fn new_rows_are_never_synced_until_marked_and_keep_their_author_sealed() {
    let fixture = Fixture::new();
    let mut store = fixture.open();
    let own = item(&store, 1, "own copy");
    let remote = item(&store, 2, "from another device");
    save(&mut store, &own);

    store
        .apply_sync(
            vec![
                SyncWrite::Save(Box::new(remote.clone())),
                SyncWrite::Created {
                    id: remote.id,
                    never_sync: false,
                    author: Some(PEER),
                },
            ],
            None,
        )
        .unwrap();

    let own_row = store.sync_row(own.id).unwrap().unwrap();
    let remote_row = store.sync_row(remote.id).unwrap().unwrap();
    assert!(own_row.never_sync);
    assert_eq!(own_row.author, None);
    assert!(!remote_row.never_sync);
    assert_eq!(remote_row.author, Some(PEER));
    assert_eq!(store.never_sync_ids().unwrap(), vec![own.id]);
    let unknown = ItemId::from_bytes([77; 16]);
    assert_eq!(
        store
            .never_sync_among([own.id, remote.id, unknown])
            .unwrap(),
        [own.id].into()
    );
    assert!(
        store
            .never_sync_among(Vec::<ItemId>::new())
            .unwrap()
            .is_empty()
    );
    assert_eq!(store.own_shown_count().unwrap(), 1);
    assert_eq!(
        store
            .sync_row_by_fingerprint(&remote.fingerprint)
            .unwrap()
            .map(|row| row.id),
        Some(remote.id)
    );
    drop(store);
    assert!(!files_contain(fixture.dir.path(), &PEER));
}

#[test]
fn stamps_and_never_sync_are_kept_when_the_item_is_saved_again() {
    let fixture = Fixture::new();
    let mut store = fixture.open();
    let it = item(&store, 1, "demo");
    save(&mut store, &it);
    let deleted = Hlc::new(5_000, 1, DEVICE);
    let pinned = Hlc::new(4_000, 0, DEVICE);

    store
        .apply_sync(
            vec![
                SyncWrite::Created {
                    id: it.id,
                    never_sync: false,
                    author: None,
                },
                SyncWrite::Stamps {
                    id: it.id,
                    deleted_at: Some(deleted),
                    pin_at: Some(pinned),
                },
                SyncWrite::NeverSync(it.id),
            ],
            None,
        )
        .unwrap();
    save(&mut store, &it.clone().touched(Hlc::new(6_000, 0, DEVICE)));

    let row = store.sync_row(it.id).unwrap().unwrap();
    assert_eq!(row.deleted_at, Some(deleted));
    assert_eq!(row.pin_at, Some(pinned));
    assert!(row.never_sync);
    assert_eq!(row.last_used, Hlc::new(6_000, 0, DEVICE));
}

#[test]
fn hidden_items_leave_the_list_and_the_limits_until_shown_again() {
    let fixture = Fixture::new();
    let mut store = fixture.open();
    let hidden = item(&store, 1, "soft-deleted");
    let shown = item(&store, 2, "still shown");
    save(&mut store, &hidden);
    save(&mut store, &shown);

    store
        .apply_sync(
            vec![SyncWrite::Hide {
                id: hidden.id,
                until_ms: 9_000,
                by: Some(PEER),
            }],
            None,
        )
        .unwrap();

    let listed: Vec<ItemId> = store.load().unwrap().items.iter().map(|i| i.id).collect();
    assert_eq!(listed, vec![shown.id]);
    let rows = store.hidden_rows().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].id, rows[0].until_ms, rows[0].by),
        (hidden.id, 9_000, Some(PEER))
    );
    assert_eq!(store.hidden_ids().unwrap(), vec![hidden.id]);
    let row = store.sync_row(hidden.id).unwrap().unwrap();
    assert_eq!(
        (row.hidden_until_ms, row.hidden_by),
        (Some(9_000), Some(PEER))
    );
    assert_eq!(store.sync_row(shown.id).unwrap().unwrap().hidden_by, None);
    assert_eq!(
        store.find_by_fingerprint(&hidden.fingerprint).unwrap(),
        Some(hidden.id)
    );
    assert!(store.get(hidden.id).unwrap().is_some());

    store
        .apply_sync(vec![SyncWrite::Show(hidden.id)], None)
        .unwrap();

    assert_eq!(store.load().unwrap().items.len(), 2);
    assert!(store.hidden_rows().unwrap().is_empty());
    assert!(store.hidden_ids().unwrap().is_empty());
    assert_eq!(store.sync_row(hidden.id).unwrap().unwrap().hidden_by, None);
}

#[test]
fn records_are_sealed_bound_to_their_key_and_found_by_link_or_order() {
    let fixture = Fixture::new();
    let mut store = fixture.open();
    let alias_key = store.blind(id(7).as_bytes());
    let link = store.blind(id(1).as_bytes());
    let writes = vec![
        SyncWrite::Put(Record {
            link: Some(link.to_vec()),
            ..record(Space::Alias, &alias_key, id(1).as_bytes())
        }),
        SyncWrite::Put(record(Space::OwnOp, &2u64.to_be_bytes(), b"second op")),
        SyncWrite::Put(record(Space::OwnOp, &1u64.to_be_bytes(), b"first op")),
        SyncWrite::Put(record(Space::OwnOp, &3u64.to_be_bytes(), b"third op")),
    ];

    store.apply_sync(writes, None).unwrap();

    assert_ne!(alias_key.as_slice(), id(7).as_bytes().as_slice());
    assert_eq!(
        store
            .record(Space::Alias, &alias_key)
            .unwrap()
            .unwrap()
            .expose(),
        id(1).as_bytes()
    );
    assert!(store.record(Space::Pending, &alias_key).unwrap().is_none());
    let linked = store.records_linked(Space::Alias, &link).unwrap();
    assert_eq!(linked.len(), 1);
    assert_eq!(linked[0].0, alias_key.to_vec());
    let after: Vec<Vec<u8>> = store
        .records_after(Space::OwnOp, &1u64.to_be_bytes())
        .unwrap()
        .into_iter()
        .map(|(_, value)| value.expose().to_vec())
        .collect();
    assert_eq!(after, vec![b"second op".to_vec(), b"third op".to_vec()]);
    drop(store);
    assert!(!files_contain(fixture.dir.path(), b"second op"));
    assert!(!files_contain(fixture.dir.path(), id(7).as_bytes()));
}

#[test]
fn records_are_counted_per_space_and_per_link() {
    let fixture = Fixture::new();
    let mut store = fixture.open();
    let peer = store.blind(&PEER);
    let other = store.blind(&[1; 32]);
    let pending = |n: u8, link: &[u8]| {
        SyncWrite::Put(Record {
            link: Some(link.to_vec()),
            ..record(Space::Pending, &[n], b"facts")
        })
    };
    let writes = vec![
        pending(1, &peer),
        pending(2, &peer),
        pending(3, &other),
        SyncWrite::Put(record(Space::Pending, &[4], b"facts")),
        SyncWrite::Put(record(Space::Alias, &[5], b"alias")),
    ];

    store.apply_sync(writes, None).unwrap();

    assert_eq!(store.count_records(Space::Pending, None).unwrap(), 4);
    assert_eq!(
        store
            .count_records(Space::Pending, Some(peer.as_slice()))
            .unwrap(),
        2
    );
    assert_eq!(
        store
            .count_records(Space::Pending, Some(other.as_slice()))
            .unwrap(),
        1
    );
    assert_eq!(
        store
            .count_records(Space::Alias, Some(peer.as_slice()))
            .unwrap(),
        0
    );
    assert_eq!(store.count_records(Space::Tombstone, None).unwrap(), 0);
}

#[test]
fn a_record_moved_to_another_key_does_not_open() {
    let fixture = Fixture::new();
    let mut store = fixture.open();
    store
        .apply_sync(
            vec![SyncWrite::Put(record(Space::Cursor, b"peer-a", b"7"))],
            None,
        )
        .unwrap();
    drop(store);
    let raw = rusqlite::Connection::open(fixture.dir.path().join(DATABASE_FILE)).unwrap();
    raw.execute("UPDATE sync_records SET key = ?1", [b"peer-b".as_slice()])
        .unwrap();
    drop(raw);

    let store = fixture.open();

    assert!(matches!(
        store.record(Space::Cursor, b"peer-b"),
        Err(StoreError::Unseal)
    ));
}

#[test]
fn a_damaged_record_is_left_out_of_listings_without_hiding_the_others() {
    let fixture = Fixture::new();
    let mut store = fixture.open();
    store
        .apply_sync(
            vec![
                SyncWrite::Put(record(Space::Cursor, b"peer-a", b"7")),
                SyncWrite::Put(record(Space::Cursor, b"peer-b", b"8")),
            ],
            None,
        )
        .unwrap();
    drop(store);
    let raw = rusqlite::Connection::open(fixture.dir.path().join(DATABASE_FILE)).unwrap();
    raw.execute(
        "UPDATE sync_records SET value = ?1 WHERE key = ?2",
        [b"damaged".as_slice(), b"peer-a".as_slice()],
    )
    .unwrap();
    drop(raw);

    let store = fixture.open();
    let listed = store.records_after(Space::Cursor, b"").unwrap();

    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].0, b"peer-b".to_vec());
    assert_eq!(listed[0].1.expose(), b"8");
}

#[test]
fn a_damaged_row_is_left_out_of_the_sync_rows_without_hiding_the_others() {
    let fixture = Fixture::new();
    let mut store = fixture.open();
    let (good, bad) = (item(&store, 1, "demo one"), item(&store, 2, "demo two"));
    save(&mut store, &good);
    save(&mut store, &bad);
    drop(store);
    let raw = rusqlite::Connection::open(fixture.dir.path().join(DATABASE_FILE)).unwrap();
    raw.execute(
        "UPDATE items SET last_used = x'00' WHERE id = ?1",
        [bad.id.as_bytes().as_slice()],
    )
    .unwrap();
    drop(raw);

    let store = fixture.open();
    let rows: Vec<ItemId> = store.sync_rows().unwrap().iter().map(|r| r.id).collect();

    assert_eq!(rows, vec![good.id]);
}

#[test]
fn records_are_purged_when_their_time_runs_out_and_dropped_on_request() {
    let fixture = Fixture::new();
    let mut store = fixture.open();
    let short = Record {
        until_ms: Some(1_000),
        ..record(Space::Pending, b"short", b"a")
    };
    let long = Record {
        until_ms: Some(5_000),
        ..record(Space::Pending, b"long", b"b")
    };
    store
        .apply_sync(
            vec![
                SyncWrite::Put(short),
                SyncWrite::Put(long),
                SyncWrite::Put(record(Space::Evicted, b"kept", b"")),
            ],
            None,
        )
        .unwrap();

    assert_eq!(store.purge_records(1_000).unwrap(), 1);
    assert!(store.record(Space::Pending, b"short").unwrap().is_none());
    assert!(store.record(Space::Pending, b"long").unwrap().is_some());
    store
        .apply_sync(
            vec![SyncWrite::Drop {
                space: Space::Pending,
                key: b"long".to_vec(),
            }],
            None,
        )
        .unwrap();
    assert!(store.record(Space::Pending, b"long").unwrap().is_none());
    store.clear_records().unwrap();
    assert!(store.record(Space::Evicted, b"kept").unwrap().is_none());
}

#[test]
fn a_failing_write_leaves_everything_as_it_was() {
    let fixture = Fixture::new();
    let mut store = fixture.open();
    let huge = Item {
        reps: vec![Representation::Image {
            format: ImageFormat::Png,
            width: 1,
            height: 1,
            bytes: SecretBytes::new(vec![1; 33 * 1024 * 1024]),
        }],
        ..item(&store, 2, "huge")
    };

    let result = store.apply_sync(
        vec![
            SyncWrite::Put(record(Space::Pending, b"before", b"x")),
            SyncWrite::Save(Box::new(huge)),
        ],
        None,
    );

    assert!(matches!(result, Err(StoreError::OutOfRange)));
    assert!(store.record(Space::Pending, b"before").unwrap().is_none());
}

#[test]
fn evicted_items_and_their_aliases_are_remembered_and_removed_rows_go() {
    let fixture = Fixture::new();
    let mut store = fixture.open();
    let limits = Limits {
        max_items: 50,
        ..Limits::default()
    };
    for n in 1..=50 {
        let it = item(&store, n, &format!("demo {n}"));
        save(&mut store, &it);
    }
    let oldest = id(1);
    let alias = store.blind(id(200).as_bytes());
    let newest = Item {
        last_used: Hlc::new(9_000, 0, DEVICE),
        ..item(&store, 51, "newest")
    };
    let alias_record = Record {
        link: Some(store.blind(oldest.as_bytes()).to_vec()),
        ..record(Space::Alias, &alias, oldest.as_bytes())
    };

    let evicted = store
        .apply_sync(
            vec![
                SyncWrite::Put(alias_record),
                SyncWrite::Save(Box::new(newest.clone())),
                SyncWrite::Created {
                    id: newest.id,
                    never_sync: false,
                    author: Some(PEER),
                },
            ],
            Some(Enforce {
                limits: &limits,
                remember_until_ms: Some(7_000),
            }),
        )
        .unwrap();

    assert_eq!(
        evicted,
        vec![Evicted {
            id: oldest,
            remote: false
        }]
    );
    let marker = store.blind(oldest.as_bytes());
    assert!(store.record(Space::Evicted, &marker).unwrap().is_some());
    assert!(store.record(Space::Evicted, &alias).unwrap().is_some());
    assert!(store.record(Space::Alias, &alias).unwrap().is_none());
    assert_eq!(store.purge_records(7_000).unwrap(), 2);

    let evicted = store
        .apply_sync(vec![SyncWrite::Remove(newest.id)], None)
        .unwrap();
    assert!(evicted.is_empty());
    assert!(store.sync_row(newest.id).unwrap().is_none());
}

#[test]
fn meta_records_can_be_removed() {
    let fixture = Fixture::new();
    let mut store = fixture.open();
    store
        .apply_sync(
            vec![SyncWrite::Meta {
                key: "sync-demo".into(),
                value: SecretBytes::new(b"value".to_vec()),
            }],
            None,
        )
        .unwrap();
    assert_eq!(
        store.read_meta("sync-demo").unwrap().unwrap().expose(),
        b"value".as_slice()
    );

    store.delete_meta("sync-demo").unwrap();

    assert!(store.read_meta("sync-demo").unwrap().is_none());
}

#[test]
fn a_version_5_history_gets_sync_columns_with_items_never_synced() {
    let fixture = Fixture::new();
    let mut store = fixture.open();
    let at = Hlc::new(2_000, 0, DEVICE);
    let pinned = item(&store, 1, "pinned before sync").with_pinned(true, at);
    let plain = item(&store, 2, "plain before sync");
    save(&mut store, &pinned);
    save(&mut store, &plain);
    drop(store);
    common::undo_to(&fixture.dir.path().join(DATABASE_FILE), 5);

    let mut store = fixture.open();

    assert_eq!(
        store.load().unwrap().items,
        vec![pinned.clone(), plain.clone()]
    );
    let pinned_row = store.sync_row(pinned.id).unwrap().unwrap();
    assert_eq!(pinned_row.pin_at, Some(at));
    assert!(pinned_row.never_sync && pinned_row.author.is_none());
    assert_eq!(store.sync_row(plain.id).unwrap().unwrap().pin_at, None);
    assert_eq!(store.never_sync_ids().unwrap().len(), 2);
    store
        .apply_sync(
            vec![SyncWrite::Put(record(Space::Tombstone, b"t", b"v"))],
            None,
        )
        .unwrap();
    drop(store);
    let version = rusqlite::Connection::open(fixture.dir.path().join(DATABASE_FILE))
        .unwrap()
        .pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);
}
