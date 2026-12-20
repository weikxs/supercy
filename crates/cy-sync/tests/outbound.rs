//! What a device sends: local changes, catch-up batches, and the budgets and pause signals on
//! the receiving side.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "tests fail loudly"
)]

mod common;

use common::{NOW_MS, device, id, image, key, png_bytes, push, signed, stamp, text};
use cy_link::{DeviceId, Identity};
use cy_model::{
    Fingerprint, Hlc, ImageFormat, Item, Representation, SensitiveReason, Sensitivity, SourceApp,
};
use cy_sync::budget::{MAX_DESTRUCTIVE_PER_MINUTE, PEER_ITEMS};
use cy_sync::catch_up::MAX_BATCH_CONTENT_BYTES;
use cy_sync::limits::{
    CATCH_UP_HORIZON_MS, CATCH_UP_ITEMS_PER_DAY, DAY_MS, MAX_BATCH_OPS, MAX_SYNC_IMAGE_BYTES,
    TOMBSTONE_RETENTION_MS,
};
use cy_sync::{
    CatchUpAllowance, InboundBudget, ItemFacts, LocalChange, OpBody, OverBudget, PauseReason,
    PauseWatch, SignedOp, build_catch_up, never_sync_at_creation, outbound,
};

const OWN: ItemFacts = ItemFacts {
    own: true,
    never_sync: false,
};

fn item(reps: Vec<Representation>, sensitivity: Sensitivity) -> Item {
    let author = device(1);
    Item {
        id: id(1),
        fingerprint: Fingerprint::of(&key(1), &reps).unwrap(),
        reps,
        source: Some(SourceApp {
            bundle_id: "com.example.editor".into(),
            name: "Demo Editor".into(),
        }),
        origin: cy_link::identity::device_tag(author.device_id()),
        first_copied_ms: NOW_MS,
        last_used: stamp(&author, NOW_MS),
        pinned: false,
        pinned_at: None,
        sensitivity,
        truncated: false,
        copy_count: 1,
        pin_key: None,
    }
}

const SENSITIVE: Sensitivity = Sensitivity::Sensitive {
    expires_at_ms: NOW_MS,
    reason: SensitiveReason::CardNumber,
};

#[test]
fn a_new_own_item_is_pushed_without_file_references_or_unsyncable_images() {
    let files = Representation::FileRef {
        names: vec!["a.txt".into()],
    };
    let gif = image(ImageFormat::Gif, b"GIF89a".to_vec());
    let huge = image(ImageFormat::Png, png_bytes(1, 1, MAX_SYNC_IMAGE_BYTES));
    let png = image(ImageFormat::Png, png_bytes(1, 1, 0));
    let copied = item(
        vec![text("demo"), files, gif, huge, png.clone()],
        Sensitivity::Normal,
    );

    let body = outbound(LocalChange::Created(&copied), OWN).unwrap();

    assert_eq!(body, push(id(1), copied.last_used, vec![text("demo"), png]));
}

#[test]
fn other_devices_items_sensitive_and_never_sync_items_are_not_pushed() {
    let normal = item(vec![text("demo")], Sensitivity::Normal);
    let sensitive = item(vec![text("demo")], SENSITIVE);
    let only_files = item(
        vec![Representation::FileRef {
            names: vec!["a.txt".into()],
        }],
        Sensitivity::Normal,
    );
    let remote = ItemFacts {
        own: false,
        never_sync: false,
    };
    let never = ItemFacts {
        own: true,
        never_sync: true,
    };

    assert_eq!(outbound(LocalChange::Created(&normal), remote), None);
    assert_eq!(outbound(LocalChange::Created(&normal), never), None);
    assert_eq!(outbound(LocalChange::Created(&sensitive), OWN), None);
    assert_eq!(outbound(LocalChange::Created(&only_files), OWN), None);
}

#[test]
fn own_operations_on_any_item_are_sent_unless_it_is_never_sync() {
    let at = stamp(&device(1), NOW_MS);
    let remote = ItemFacts::default();
    let never = ItemFacts {
        own: false,
        never_sync: true,
    };

    assert_eq!(
        outbound(LocalChange::Used { id: id(2), at }, remote),
        Some(OpBody::Touch {
            id: id(2),
            last_used: at
        })
    );
    assert_eq!(
        outbound(LocalChange::Deleted { id: id(2), at }, remote),
        Some(OpBody::Delete { id: id(2), at })
    );
    assert_eq!(
        outbound(
            LocalChange::PinChanged {
                id: id(2),
                pinned: true,
                at
            },
            remote
        ),
        Some(OpBody::Pin {
            id: id(2),
            pinned: true,
            at
        })
    );
    assert_eq!(
        outbound(
            LocalChange::Folded {
                remote: id(3),
                local: id(2),
                at
            },
            remote
        ),
        Some(OpBody::Redirect {
            from: id(3),
            to: id(2),
            at
        })
    );
    assert_eq!(
        outbound(LocalChange::Cleared { watermark: at }, never),
        Some(OpBody::Clear { watermark: at })
    );
    assert_eq!(outbound(LocalChange::Used { id: id(2), at }, never), None);
    assert_eq!(
        outbound(LocalChange::Deleted { id: id(2), at }, never),
        None
    );
}

#[test]
fn an_item_that_turns_sensitive_is_deleted_elsewhere() {
    let at = stamp(&device(1), NOW_MS);

    assert_eq!(
        outbound(LocalChange::BecameSensitive { id: id(4), at }, OWN),
        Some(OpBody::Delete { id: id(4), at })
    );
}

#[test]
fn items_created_sensitive_or_while_recording_is_paused_never_sync() {
    assert!(never_sync_at_creation(SENSITIVE, false));
    assert!(never_sync_at_creation(Sensitivity::Normal, true));
    assert!(!never_sync_at_creation(Sensitivity::Normal, false));
}

// ---- Catch-up -------------------------------------------------------------------------------

struct Log {
    author: Identity,
    ops: Vec<SignedOp>,
}

impl Log {
    fn new() -> Self {
        Self {
            author: device(1),
            ops: Vec::new(),
        }
    }

    fn add(&mut self, body: impl FnOnce(Hlc) -> OpBody, wall_ms: u64) -> u64 {
        let seq = u64::try_from(self.ops.len()).unwrap() + 1;
        let body = body(stamp(&self.author, wall_ms));
        self.ops.push(signed(&self.author, seq, body));
        seq
    }

    fn push(&mut self, n: u8, wall_ms: u64) -> u64 {
        self.add(
            |at| push(id(n), at, vec![text(&format!("demo-{n}"))]),
            wall_ms,
        )
    }
}

fn seqs(ops: &[SignedOp]) -> Vec<u64> {
    ops.iter().map(|op| op.seq).collect()
}

#[test]
fn catch_up_sends_what_is_missing_without_what_is_superseded_or_too_old() {
    let mut log = Log::new();
    let old = log.push(1, NOW_MS - CATCH_UP_HORIZON_MS - 1);
    let old_delete = log.add(
        |at| OpBody::Delete { id: id(1), at },
        NOW_MS - CATCH_UP_HORIZON_MS - 1,
    );
    let ancient_delete = log.add(
        |at| OpBody::Delete { id: id(9), at },
        NOW_MS - TOMBSTONE_RETENTION_MS - 1,
    );
    let recent = log.push(2, NOW_MS - 10);
    let first_pin = log.add(
        |at| OpBody::Pin {
            id: id(2),
            pinned: true,
            at,
        },
        NOW_MS - 9,
    );
    let first_clear = log.add(|watermark| OpBody::Clear { watermark }, NOW_MS - 8);
    let last_pin = log.add(
        |at| OpBody::Pin {
            id: id(2),
            pinned: false,
            at,
        },
        NOW_MS - 7,
    );
    let last_clear = log.add(|watermark| OpBody::Clear { watermark }, NOW_MS - 6);
    let secret = log.push(3, NOW_MS - 5);
    let secret_delete = log.add(|at| OpBody::Delete { id: id(3), at }, NOW_MS - 4);

    let batch = build_catch_up(&log.ops, 0, 200, NOW_MS, &|item| item == id(3));
    let later = build_catch_up(&log.ops, last_pin, 200, NOW_MS, &|_| false);

    assert_eq!(
        seqs(&batch.ops),
        [old_delete, recent, last_pin, last_clear, secret_delete]
    );
    assert!(!batch.more);
    assert_eq!(batch.through_seq, secret_delete);
    assert_eq!(seqs(&later.ops), [last_clear, secret, secret_delete]);
    let _ = (old, ancient_delete, first_pin, first_clear);
}

#[test]
fn catch_up_sends_the_newest_items_within_the_allowance() {
    let mut log = Log::new();
    let pushes: Vec<u64> = (1..=5)
        .map(|n| log.push(n, NOW_MS - 100 + u64::from(n)))
        .collect();
    let delete = log.add(|at| OpBody::Delete { id: id(1), at }, NOW_MS);

    let batch = build_catch_up(&log.ops, 0, 2, NOW_MS, &|_| false);
    let nothing_after = build_catch_up(&log.ops, delete, 2, NOW_MS, &|_| false);

    assert_eq!(seqs(&batch.ops), [pushes[3], pushes[4], delete]);
    assert_eq!(batch.through_seq, delete);
    assert!(nothing_after.ops.is_empty());
    assert_eq!(nothing_after.through_seq, delete);
}

#[test]
fn large_catch_up_is_split_into_batches() {
    let mut log = Log::new();
    for _ in 0..MAX_BATCH_OPS + 10 {
        log.add(
            |watermark| OpBody::Delete {
                id: id(1),
                at: watermark,
            },
            NOW_MS,
        );
    }
    let mut images = Log::new();
    for n in 0..3 {
        let bytes = png_bytes(1, 1, MAX_BATCH_CONTENT_BYTES / 2);
        images.add(
            |at| push(id(n), at, vec![image(ImageFormat::Png, bytes)]),
            NOW_MS,
        );
    }

    let first = build_catch_up(&log.ops, 0, 200, NOW_MS, &|_| false);
    let second = build_catch_up(&log.ops, first.through_seq, 200, NOW_MS, &|_| false);
    let image_batch = build_catch_up(&images.ops, 0, 200, NOW_MS, &|_| false);

    assert_eq!(first.ops.len(), MAX_BATCH_OPS);
    assert!(first.more);
    assert_eq!(first.through_seq, u64::try_from(MAX_BATCH_OPS).unwrap());
    assert_eq!(second.ops.len(), 10);
    assert!(!second.more);
    assert_eq!(image_batch.ops.len(), 1);
    assert!(image_batch.more);
    assert_eq!(image_batch.through_seq, 1);
}

// ---- Budgets and pauses ---------------------------------------------------------------------

fn peer(n: u8) -> DeviceId {
    device(n).device_id()
}

fn touch(n: u8) -> OpBody {
    OpBody::Touch {
        id: id(n),
        last_used: stamp(&device(1), NOW_MS),
    }
}

#[test]
fn each_peer_may_send_a_burst_of_twenty_then_one_a_second() {
    let mut budget = InboundBudget::new(NOW_MS);
    for n in 0..PEER_ITEMS.burst {
        assert_eq!(budget.admit(peer(1), &touch(1), NOW_MS), Ok(()), "item {n}");
    }

    assert_eq!(
        budget.admit(peer(1), &touch(1), NOW_MS),
        Err(OverBudget::PeerItems)
    );
    assert_eq!(budget.admit(peer(2), &touch(1), NOW_MS), Ok(()));
    assert_eq!(budget.admit(peer(1), &touch(1), NOW_MS + 1_000), Ok(()));
    assert_eq!(
        budget.admit(
            peer(1),
            &OpBody::Delete {
                id: id(1),
                at: stamp(&device(1), NOW_MS)
            },
            NOW_MS + 1_000
        ),
        Ok(())
    );
}

#[test]
fn images_are_limited_per_peer_per_hour() {
    let mut budget = InboundBudget::new(NOW_MS);
    let picture = |n: u8| {
        push(
            id(n),
            stamp(&device(1), NOW_MS),
            vec![image(ImageFormat::Png, png_bytes(1, 1, 5 * 1024 * 1024))],
        )
    };
    let mut admitted = 0;
    for n in 0..10 {
        if budget.admit(peer(1), &picture(n), NOW_MS).is_ok() {
            admitted += 1;
        }
    }

    assert_eq!(admitted, 6);
    assert_eq!(
        budget.admit(peer(1), &picture(11), NOW_MS),
        Err(OverBudget::PeerImages)
    );
}

#[test]
fn all_peers_together_have_a_budget() {
    let mut budget = InboundBudget::new(NOW_MS);
    let mut refused = None;
    'peers: for p in 1..=5 {
        for _ in 0..PEER_ITEMS.burst {
            if let Err(reason) = budget.admit(peer(p), &touch(1), NOW_MS) {
                refused = Some(reason);
                break 'peers;
            }
        }
    }

    assert_eq!(refused, Some(OverBudget::GlobalItems));
}

#[test]
fn all_peers_together_have_an_image_budget() {
    let mut budget = InboundBudget::new(NOW_MS);
    let picture = push(
        id(1),
        stamp(&device(1), NOW_MS),
        vec![image(ImageFormat::Png, png_bytes(1, 1, 5 * 1024 * 1024))],
    );
    let mut refused = None;
    'peers: for p in 1..=5 {
        for _ in 0..6 {
            if let Err(reason) = budget.admit(peer(p), &picture, NOW_MS) {
                refused = Some(reason);
                break 'peers;
            }
        }
    }

    assert_eq!(refused, Some(OverBudget::GlobalImages));
}

#[test]
fn many_deletes_or_unpins_in_a_minute_pause_the_peer() {
    let mut watch = PauseWatch::default();
    let at = stamp(&device(1), NOW_MS);
    let unpin = OpBody::Pin {
        id: id(1),
        pinned: false,
        at,
    };
    let delete = OpBody::Delete { id: id(1), at };

    assert_eq!(watch.note_op(peer(1), &touch(1), NOW_MS), None);
    for n in 0..MAX_DESTRUCTIVE_PER_MINUTE {
        let body = if n % 2 == 0 { &unpin } else { &delete };
        assert_eq!(watch.note_op(peer(1), body, NOW_MS), None);
    }
    assert_eq!(
        watch.note_op(peer(1), &delete, NOW_MS),
        Some(PauseReason::ManyDeletes)
    );
    assert_eq!(watch.note_op(peer(2), &delete, NOW_MS), None);
    assert_eq!(watch.note_op(peer(1), &delete, NOW_MS + 61_000), None);
}

#[test]
fn pushing_out_a_tenth_of_the_own_history_in_an_hour_pauses_the_peer() {
    let mut watch = PauseWatch::default();

    assert_eq!(watch.note_evictions(peer(1), 0, 100, NOW_MS), None);
    assert_eq!(watch.note_evictions(peer(1), 5, 95, NOW_MS), None);
    assert_eq!(watch.note_evictions(peer(1), 5, 90, NOW_MS + 1_000), None);
    assert_eq!(
        watch.note_evictions(peer(1), 1, 89, NOW_MS + 2_000),
        Some(PauseReason::EvictsLocalHistory)
    );
    assert_eq!(
        watch.note_evictions(peer(1), 1, 88, NOW_MS + 3_700_000),
        None
    );
}

#[test]
fn catch_up_sends_each_peer_two_hundred_items_a_day() {
    let mut allowance = CatchUpAllowance::default();

    assert_eq!(allowance.remaining(peer(1), NOW_MS), CATCH_UP_ITEMS_PER_DAY);
    allowance.record(peer(1), 150, NOW_MS);
    allowance.record(peer(1), 60, NOW_MS + 1);

    assert_eq!(allowance.remaining(peer(1), NOW_MS + 2), 0);
    assert_eq!(
        allowance.remaining(peer(2), NOW_MS + 2),
        CATCH_UP_ITEMS_PER_DAY
    );
    assert_eq!(allowance.remaining(peer(1), NOW_MS + DAY_MS), 140);
    assert_eq!(
        allowance.remaining(peer(1), NOW_MS + DAY_MS + 1),
        CATCH_UP_ITEMS_PER_DAY
    );
}
