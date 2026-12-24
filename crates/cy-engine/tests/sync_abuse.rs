//! Abuse a member can try with valid operations, and what it gets: clocks pushed ahead do not
//! hold deletes back, deletes stamped ahead wait instead of ending the session, redirects never
//! remove a live item, pins and catch-up requests are rationed, pauses survive a restart.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers fail loudly, like the tests themselves"
)]

mod sync_support;

use cy_engine::SyncFault;
use cy_sync::budget::{CATCH_UP_REQUESTS, IGNORED_CATCH_UP_REQUESTS};
use cy_sync::limits::{MAX_PENDING_PER_PEER, MAX_WATERMARK_AHEAD_MS, SOFT_DELETE_MS};
use cy_sync::{CatchUpRequest, Message, OpBody, PauseReason};
use sync_support::{
    MINUTE, T0, assert_clean, connected, copied, identity, item_id, op_frame, previews, receive,
    session, shown, stamp, text,
};

#[test]
fn a_use_stamped_ahead_does_not_push_this_devices_deletes_ahead() {
    let mut devices = connected(3);
    let peer = devices[1].id;
    let author = identity(&devices[0], 1);
    let mine = copied(&mut devices[0].engine, "own note", T0 + 1_000);
    assert_clean(&session(&mut devices, 0, 2, T0 + 1_500));
    let push = OpBody::Push {
        id: item_id(1),
        last_used: stamp(&author, T0 + 2_000),
        reps: text("demo note"),
    };
    // Nine minutes ahead: within what item operations may be, far beyond what deletes may be.
    let ahead = OpBody::Touch {
        id: item_id(1),
        last_used: stamp(&author, T0 + 2_000 + 9 * MINUTE),
    };
    let frame = op_frame(&devices[0], &author, 1, push);
    assert!(!receive(&mut devices[0], peer, &frame, T0 + 2_000).closes_session());
    let frame = op_frame(&devices[0], &author, 2, ahead);
    assert!(!receive(&mut devices[0], peer, &frame, T0 + 3_000).closes_session());

    devices[0].engine.delete(mine, T0 + 4_000).unwrap();
    let reports = session(&mut devices, 0, 2, T0 + 5_000);

    // Device 2 (whose clock agrees with device 0's) takes the delete at once.
    assert_clean(&reports);
    assert_eq!(reports.iter().map(|r| r.deferred).sum::<u32>(), 0);
    assert!(previews(&devices[2].engine).is_empty());
}

/// Device 1's item "demo note", pushed then used nine minutes ahead, as devices `to` hold it.
fn used_ahead(devices: &mut [sync_support::Device], to: &[usize]) {
    let peer = devices[1].id;
    let author = identity(&devices[0], 1);
    let push = OpBody::Push {
        id: item_id(1),
        last_used: stamp(&author, T0 + 2_000),
        reps: text("demo note"),
    };
    let ahead = OpBody::Touch {
        id: item_id(1),
        last_used: stamp(&author, T0 + 2_000 + 9 * MINUTE),
    };
    for &device in to {
        for (seq, body) in [(1, push.clone()), (2, ahead.clone())] {
            let frame = op_frame(&devices[device], &author, seq, body);
            let report = receive(&mut devices[device], peer, &frame, T0 + 3_000);
            assert!(!report.closes_session());
        }
    }
}

#[test]
fn a_paste_after_a_use_stamped_ahead_keeps_a_later_delete_after_it() {
    let mut devices = connected(3);
    assert_clean(&session(&mut devices, 1, 2, T0));
    used_ahead(&mut devices, &[0, 2]);

    // Pasted here before this clock reaches the use device 2 holds, then deleted.
    devices[0].engine.mark_used(item_id(1), T0 + 4_000).unwrap();
    devices[0].engine.delete(item_id(1), T0 + 5_000).unwrap();
    let early = session(&mut devices, 0, 2, T0 + 6_000);
    let late = session(&mut devices, 0, 2, T0 + 12 * MINUTE);

    // The delete follows that use: device 2 holds it back until its clock caught up, then
    // takes it, instead of keeping the item for good.
    assert_clean(&early);
    assert_clean(&late);
    assert!(previews(&devices[0].engine).is_empty());
    assert!(
        !previews(&devices[2].engine).contains("demo note"),
        "deleted everywhere, not only here"
    );
}

#[test]
fn deleting_an_item_used_ahead_does_not_push_a_later_clear_ahead() {
    let mut devices = connected(3);
    used_ahead(&mut devices, &[0]);
    devices[0].engine.delete(item_id(1), T0 + 4_000).unwrap();
    devices[0].engine.clear(false, T0 + 5_000).unwrap();

    // Device 2 copies something after that clear.
    copied(&mut devices[2].engine, "later note", T0 + 2 * MINUTE);
    let reports = session(&mut devices, 0, 2, T0 + 12 * MINUTE);

    assert_clean(&reports);
    assert_eq!(
        previews(&devices[2].engine),
        ["later note".into()].into(),
        "the clear hides only what was copied before it"
    );
}

#[test]
fn a_delete_stamped_ahead_waits_instead_of_closing_the_session() {
    let mut devices = connected(2);
    let peer = devices[1].id;
    let author = identity(&devices[0], 1);
    let push = OpBody::Push {
        id: item_id(1),
        last_used: stamp(&author, T0 + 1_000),
        reps: text("demo note"),
    };
    // A device whose clock runs a minute ahead of this one.
    let delete = OpBody::Delete {
        id: item_id(1),
        at: stamp(&author, T0 + 61_000),
    };
    let delete = op_frame(&devices[0], &author, 2, delete);
    let frame = op_frame(&devices[0], &author, 1, push);
    assert!(!receive(&mut devices[0], peer, &frame, T0 + 1_000).closes_session());

    let early = receive(&mut devices[0], peer, &delete, T0 + 2_000);
    let kept = previews(&devices[0].engine);
    let late = receive(&mut devices[0], peer, &delete, T0 + 60_000);

    assert!(!early.closes_session());
    assert_eq!(early.deferred, 1);
    assert_eq!(kept, ["demo note".into()].into());
    assert!(!late.closes_session());
    assert_eq!(late.deferred, 0);
    assert!(devices[0].engine.is_empty());
}

#[test]
fn a_delete_left_for_later_is_asked_for_again_once_it_can_be_taken() {
    let mut devices = connected(2);
    let peer = devices[1].id;
    let author = identity(&devices[0], 1);
    let push = OpBody::Push {
        id: item_id(1),
        last_used: stamp(&author, T0 + 1_000),
        reps: text("demo note"),
    };
    let delete = OpBody::Delete {
        id: item_id(1),
        at: stamp(&author, T0 + 61_000),
    };
    let push = op_frame(&devices[0], &author, 1, push);
    let delete = op_frame(&devices[0], &author, 2, delete);
    let _ = devices[0].engine.sync_hello(peer).unwrap();
    assert!(!receive(&mut devices[0], peer, &push, T0 + 1_000).closes_session());

    let early = receive(&mut devices[0], peer, &delete, T0 + 2_000);
    let retry = early.retry_at_ms.unwrap();
    let request = devices[0].engine.sync_catch_up(peer, retry).unwrap();

    assert_eq!(early.deferred, 1);
    assert_eq!(retry, T0 + 61_000 - MAX_WATERMARK_AHEAD_MS);
    assert_eq!(request.len(), 1);
    assert_eq!(
        Message::decode(&request[0]).unwrap(),
        Message::CatchUpRequest(CatchUpRequest { after_seq: 1 }),
        "from what was taken"
    );
    let taken = receive(&mut devices[0], peer, &delete, retry);
    assert_eq!((taken.deferred, taken.retry_at_ms), (0, None));
    assert!(devices[0].engine.is_empty());
    devices[0].engine.sync_session_closed(peer);
    assert!(
        devices[0]
            .engine
            .sync_catch_up(peer, retry)
            .unwrap()
            .is_empty(),
        "a new session's hello asks instead"
    );
}

#[test]
fn a_redirect_onto_a_tombstone_keeps_the_live_item() {
    let mut devices = connected(2);
    let peer = devices[1].id;
    let author = identity(&devices[0], 1);
    let old = copied(&mut devices[0].engine, "demo note", T0 + 1_000);
    devices[0].engine.delete(old, T0 + 2_000).unwrap();
    let later = T0 + SOFT_DELETE_MS + 10 * MINUTE;
    // The soft delete runs out: the content goes, a tombstone with its fingerprint stays.
    devices[0].engine.tick(later).unwrap();
    let new = copied(&mut devices[0].engine, "demo note", later);
    devices[0].engine.set_pinned(new, true, later + 1).unwrap();
    assert_ne!(new, old);
    let redirect = OpBody::Redirect {
        from: new,
        to: old,
        at: stamp(&author, later + 2),
    };

    let frame = op_frame(&devices[0], &author, 1, redirect);
    let report = receive(&mut devices[0], peer, &frame, later + 3);

    assert!(!report.closes_session());
    assert_eq!(
        shown(&devices[0].engine),
        [("demo note".into(), true)].into()
    );
}

#[test]
fn pins_of_unknown_ids_are_charged_and_kept_only_up_to_a_bound() {
    let mut devices = connected(2);
    let peer = devices[1].id;
    let author = identity(&devices[0], 1);
    let pin = |n: u32, at: u64| OpBody::Pin {
        id: item_id(n),
        pinned: true,
        at: stamp(&author, at),
    };

    // A burst: pins cost from the operations budget like any other operation.
    let mut throttled = 0;
    for seq in 1..=61u32 {
        let frame = op_frame(&devices[0], &author, u64::from(seq), pin(seq, T0 + 1_000));
        let report = receive(&mut devices[0], peer, &frame, T0 + 1_000);
        throttled += report.throttled;
        // What is left for later is asked for again a little later.
        assert_eq!(
            report.retry_at_ms.is_some_and(|at| at > T0 + 1_000),
            report.throttled > 0
        );
    }
    // Within the budget, but past the bound on pending facts: the rest is dropped.
    let total = u32::try_from(MAX_PENDING_PER_PEER).unwrap() + 5;
    let mut dropped = 0;
    for seq in 61..=total {
        let now = T0 + 2_000 + u64::from(seq) * 500;
        let frame = op_frame(&devices[0], &author, u64::from(seq), pin(seq, now));
        let report = receive(&mut devices[0], peer, &frame, now);
        assert_eq!(report.throttled, 0, "pin {seq}");
        assert!(!report.closes_session(), "pin {seq}");
        dropped += report.dropped;
    }

    assert_eq!(throttled, 1);
    assert_eq!(dropped, 5);
}

#[test]
fn a_peer_that_keeps_asking_for_catch_up_is_left_unanswered_then_closed() {
    let mut devices = connected(2);
    let peer = devices[1].id;
    copied(&mut devices[0].engine, "demo note", T0 + 1_000);
    let request = Message::CatchUpRequest(CatchUpRequest { after_seq: 0 })
        .encode()
        .to_vec();
    let now = T0 + 10 * MINUTE;

    for n in 0..CATCH_UP_REQUESTS.burst {
        let report = receive(&mut devices[0], peer, &request, now);
        assert!(!report.closes_session(), "request {n}");
        assert!(!report.replies.is_empty(), "request {n}");
    }
    // An honest peer may ask too often after a run of gaps: it is not answered, but stays.
    for n in 0..IGNORED_CATCH_UP_REQUESTS.burst {
        let report = receive(&mut devices[0], peer, &request, now);
        assert!(!report.closes_session(), "extra request {n}");
        assert!(report.replies.is_empty(), "extra request {n}");
    }
    let flood = receive(&mut devices[0], peer, &request, now);

    assert_eq!(flood.fault, Some(SyncFault::TooManyRequests));
    assert!(flood.replies.is_empty());
    assert!(!receive(&mut devices[0], peer, &request, now + MINUTE).closes_session());
}

#[test]
fn a_paused_peer_stays_paused_after_a_restart_until_resumed() {
    let mut devices = connected(2);
    let peer = devices[1].id;
    let author = identity(&devices[0], 1);
    for seq in 1..=21u32 {
        let body = OpBody::Delete {
            id: item_id(seq),
            at: stamp(&author, T0 + u64::from(seq)),
        };
        let frame = op_frame(&devices[0], &author, u64::from(seq), body);
        receive(&mut devices[0], peer, &frame, T0 + 1_000);
    }
    assert_eq!(
        devices[0].engine.paused_peers(),
        vec![(peer, PauseReason::ManyDeletes)]
    );

    devices[0].reopen(T0 + 2_000);
    let paused = devices[0].engine.paused_peers();
    let this = devices[0].id;
    let hello = devices[1].engine.sync_hello(this).unwrap();
    let refused = receive(&mut devices[0], peer, &hello[0], T0 + 3_000);
    devices[0].engine.resume_peer(peer).unwrap();
    devices[0].reopen(T0 + 4_000);

    assert_eq!(paused, vec![(peer, PauseReason::ManyDeletes)]);
    assert_eq!(
        refused.fault,
        Some(SyncFault::Paused(PauseReason::ManyDeletes))
    );
    assert!(devices[0].engine.paused_peers().is_empty());
}
