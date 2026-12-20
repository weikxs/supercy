//! When the engine asks to be ticked: the soonest expiry of an unpinned sensitive item, followed
//! through pins, deletes and restarts.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers fail loudly, like the tests themselves"
)]

use cy_engine::{Engine, IngestOutcome};
use cy_model::{ClipEntry, ClipboardSnapshot, ItemId};
use cy_platform::MemoryKeyStore;

const T0: u64 = 1_700_000_000_000;
/// How long a sensitive item is kept by default.
const KEPT: u64 = 120_000;

fn secret(n: u8, at: u64) -> ClipboardSnapshot {
    ClipboardSnapshot {
        entries: vec![ClipEntry::with_data(
            "public.utf8-plain-text",
            format!("-----BEGIN {}PRIVATE KEY-----\ndemo {n}", "EC ").into_bytes(),
        )],
        front_app: None,
        captured_at_ms: at,
    }
}

fn stored(engine: &mut Engine, n: u8, at: u64) -> (ItemId, Option<u64>) {
    let report = engine.ingest(&secret(n, at)).unwrap();
    match report.outcome {
        IngestOutcome::Stored { id, .. } => (id, report.next_tick_ms),
        other => panic!("expected Stored, got {other:?}"),
    }
}

#[test]
fn the_next_tick_follows_the_soonest_unpinned_sensitive_item() {
    let dir = tempfile::tempdir().unwrap();
    let keys = MemoryKeyStore::new();
    let mut engine = Engine::open(dir.path(), &keys, T0).unwrap();

    let (first, due) = stored(&mut engine, 1, T0);
    assert_eq!(due, Some(T0 + KEPT));
    let (second, due) = stored(&mut engine, 2, T0 + 10_000);
    assert_eq!(due, Some(T0 + KEPT));

    engine.set_pinned(first, true, T0 + 20_000).unwrap();
    assert_eq!(engine.tick(T0 + 20_001).unwrap(), Some(T0 + 10_000 + KEPT));
    engine.set_pinned(first, false, T0 + 21_000).unwrap();
    assert_eq!(engine.tick(T0 + 21_001).unwrap(), Some(T0 + KEPT));

    assert!(engine.delete(first, T0 + 22_000).unwrap());
    assert_eq!(engine.tick(T0 + 22_001).unwrap(), Some(T0 + 10_000 + KEPT));

    drop(engine);
    let mut engine = Engine::open(dir.path(), &keys, T0 + 23_000).unwrap();
    assert_eq!(engine.tick(T0 + 23_001).unwrap(), Some(T0 + 10_000 + KEPT));
    assert_eq!(engine.tick(T0 + 10_000 + KEPT).unwrap(), None);
    assert!(engine.is_empty());
    assert!(engine.payload(second).is_err());
}

#[test]
fn copying_a_sensitive_item_again_moves_its_expiry() {
    let dir = tempfile::tempdir().unwrap();
    let keys = MemoryKeyStore::new();
    let mut engine = Engine::open(dir.path(), &keys, T0).unwrap();
    let (id, _) = stored(&mut engine, 1, T0);

    let report = engine.ingest(&secret(1, T0 + 50_000)).unwrap();

    assert_eq!(report.outcome, IngestOutcome::Updated { id });
    assert_eq!(report.next_tick_ms, Some(T0 + 50_000 + KEPT));
    assert_eq!(engine.tick(T0 + KEPT).unwrap(), Some(T0 + 50_000 + KEPT));
    assert_eq!(engine.len(), 1);
}
