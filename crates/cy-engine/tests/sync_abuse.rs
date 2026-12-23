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
use cy_sync::budget::CATCH_UP_REQUESTS;
use cy_sync::limits::{MAX_PENDING_PER_PEER, SOFT_DELETE_MS};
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
    assert!(
        !receive(
            &mut devices[0],
            peer,
            &op_frame(&devices[0], &author, 1, push),
            T0 + 2_000
        )
        .closes_session()
    );
    assert!(
        !receive(
            &mut devices[0],
            peer,
            &op_frame(&devices[0], &author, 2, ahead),
            T0 + 3_000
        )
        .closes_session()
    );

    devices[0].engine.delete(mine, T0 + 4_000).unwrap();
    let reports = session(&mut devices, 0, 2, T0 + 5_000);

    // Device 2 (whose clock agrees with device 0's) takes the delete at once.
    assert_clean(&reports);
    assert_eq!(reports.iter().map(|r| r.deferred).sum::<u32>(), 0);
    assert!(previews(&devices[2].engine).is_empty());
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
    assert!(
        !receive(
            &mut devices[0],
            peer,
            &op_frame(&devices[0], &author, 1, push),
            T0 + 1_000
        )
        .closes_session()
    );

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

    let report = receive(
        &mut devices[0],
        peer,
        &op_frame(&devices[0], &author, 1, redirect),
        later + 3,
    );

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
        throttled += receive(&mut devices[0], peer, &frame, T0 + 1_000).throttled;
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
fn a_peer_that_keeps_asking_for_catch_up_has_its_session_closed() {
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
    let hello = devices[1].engine.sync_hello(devices[0].id).unwrap();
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
