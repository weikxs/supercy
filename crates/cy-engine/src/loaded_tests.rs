//! Opening the history from list entries gives the state that opening it from the full items
//! gave: the same summaries and the same answer to every search.

use cy_model::{
    DeviceTag, Fingerprint, ImageFormat, Item, RepKind, Representation, SecretBytes, SecretString,
    SensitiveReason, Sensitivity, SourceApp,
};
use cy_platform::MemoryKeyStore;
use cy_search::{ListOrder, MatchMode, PinPosition, Query, SortOrder};
use cy_store::{DATABASE_FILE, Limits, SyncWrite};

use super::*;

const DEVICE: DeviceTag = DeviceTag([5; 8]);

/// The state as it was built before list entries: from every full item.
fn from_items(store: &Store) -> Loaded {
    let mut loaded = Loaded::empty();
    store
        .for_each(|read| match read {
            Ok(item) => {
                loaded.index.push(&IndexDoc::from_item(&item));
                loaded.summaries.insert(item.id, ItemSummary::of(&item));
                loaded.newest = loaded.newest.max(Some(item.last_used));
            }
            Err(_) => loaded.unreadable += 1,
        })
        .unwrap();
    loaded
}

fn text(value: &str) -> Representation {
    Representation::PlainText(SecretString::from(value))
}

fn image(width: u32, height: u32) -> Representation {
    Representation::Image {
        format: ImageFormat::Png,
        width,
        height,
        bytes: SecretBytes::new(vec![7; 64]),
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
        first_copied_ms: 1_000 + n * 7 % 13,
        last_used: Hlc::new(2_000 + n, 0, DEVICE),
        pinned: false,
        pinned_at: None,
        sensitivity: Sensitivity::Normal,
        truncated: false,
        copy_count: u32::try_from(n % 4 + 1).unwrap(),
        pin_key: None,
    }
}

fn contents() -> Vec<Vec<Representation>> {
    let spaced = format!(
        "{}Lead {} middle\n\n\t{}",
        " ".repeat(900),
        " ".repeat(2_000),
        "word ".repeat(400)
    );
    vec![
        vec![text("Hello   World\n\n示例 text")],
        vec![text(&spaced)],
        vec![text(&format!("{}tail", "\u{130}".repeat(300)))],
        vec![text(&"会议纪要报销银行通知".repeat(80))],
        vec![text("   \n\t  ")],
        vec![Representation::RichText {
            rtf: Some(SecretBytes::from(&b"{\\rtf1 demo}"[..])),
            html: Some(SecretString::from("<b>Rich</b>")),
            plain: SecretString::from("Rich 会议纪要 content"),
        }],
        vec![Representation::Url {
            url: SecretString::from("https://example.com/release/notes"),
            title: Some(SecretString::from("Release notes")),
        }],
        vec![image(640, 480)],
        vec![image(3, 4), text("caption for an image")],
        vec![Representation::FileRef {
            names: vec![
                "file:///tmp/supercy-test/Demo%20File.txt".into(),
                "file:///tmp/supercy-test/folder/".into(),
                "file:///tmp/%E7%A4%BA%E4%BE%8B.txt".into(),
            ],
        }],
        vec![text("pinned and sensitive secret")],
        vec![text("expiring sensitive token")],
        vec![text("truncated without a source")],
        vec![text("hidden from the list")],
        vec![text("damaged row")],
    ]
}

/// Saves every kind of item; returns the id of the row damaged afterwards.
fn fill(store: &mut Store) -> ItemId {
    let limits = Limits {
        max_items: 10_000,
        max_image_total_bytes: u64::MAX,
    };
    let mut damaged = None;
    for (n, reps) in (1..).zip(contents()) {
        let base = item(store, n, reps);
        let changed = match n {
            11 => Item {
                pinned: true,
                pinned_at: Some(Hlc::new(1_500, 0, DEVICE)),
                pin_key: Some('q'),
                sensitivity: Sensitivity::Sensitive {
                    expires_at_ms: 9_000,
                    reason: SensitiveReason::HighEntropy,
                },
                ..base
            },
            12 => Item {
                sensitivity: Sensitivity::Sensitive {
                    expires_at_ms: 8_000,
                    reason: SensitiveReason::HighEntropy,
                },
                ..base
            },
            13 => Item {
                truncated: true,
                source: None,
                copy_count: 9,
                ..base
            },
            _ => base,
        };
        store.save(&changed, &limits).unwrap();
        match n {
            14 => {
                let hide = SyncWrite::Hide {
                    id: changed.id,
                    until_ms: 50_000,
                    by: None,
                };
                store.apply_sync(vec![hide], None).unwrap();
            }
            15 => damaged = Some(changed.id),
            _ => {}
        }
    }
    damaged.unwrap()
}

/// Flips one byte of the sealed body and of the sealed summary of `id`.
fn damage(dir: &std::path::Path, id: ItemId) {
    let raw = rusqlite::Connection::open(dir.join(DATABASE_FILE)).unwrap();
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
}

fn orders() -> Vec<ListOrder> {
    let sorts = [
        SortOrder::LastUsed,
        SortOrder::FirstCopied,
        SortOrder::CopyCount,
    ];
    let pins = [PinPosition::Top, PinPosition::Bottom];
    sorts
        .iter()
        .flat_map(|&sort| pins.iter().map(move |&pins| ListOrder { sort, pins }))
        .collect()
}

#[test]
fn opening_from_list_entries_equals_opening_from_full_items() {
    let dir = tempfile::tempdir().unwrap();
    let keys = MemoryKeyStore::new();
    let mut store = Store::open(dir.path(), &keys).unwrap();
    let damaged = fill(&mut store);
    drop(store);
    damage(dir.path(), damaged);
    let store = Store::open(dir.path(), &keys).unwrap();

    let old = from_items(&store);
    let new = Loaded::from_store(&store).unwrap();

    assert_eq!(new.summaries.len(), contents().len() - 2);
    assert_eq!(new.summaries, old.summaries);
    assert_eq!(new.newest, old.newest);
    assert_eq!((new.unreadable, old.unreadable), (1, 1));
    assert_eq!(new.index.len(), old.index.len());
    assert_eq!(new.index.heap_bytes(), old.index.heap_bytes());
    let queries = [
        "",
        "a",
        "hello world",
        "示例",
        "shili",
        "hyjy",
        "huiyi",
        "word",
        "lead middle",
        "tail",
        "i\u{307}",
        "demo file",
        "release",
        "https",
        "rich",
        "secret",
        "zzzz",
        "e x",
        "^re.*s$",
        "[",
    ];
    let kinds = [
        None,
        Some(RepKind::Text),
        Some(RepKind::RichText),
        Some(RepKind::Url),
        Some(RepKind::Image),
        Some(RepKind::FileRef),
    ];
    let modes = [
        MatchMode::Fuzzy,
        MatchMode::Exact,
        MatchMode::Regex,
        MatchMode::Mixed,
    ];
    for query in queries {
        for mode in modes {
            let parsed = Query::parse(query, mode);
            for kind in kinds {
                for order in orders() {
                    assert_eq!(
                        new.index.search(&parsed, kind, order, 100),
                        old.index.search(&parsed, kind, order, 100),
                        "{query:?} {mode:?} {kind:?} {order:?}"
                    );
                }
            }
        }
    }
}
