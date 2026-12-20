//! What a faulty or abusive peer gets: sessions closed for malformed, forged, forwarded or
//! future-stamped operations; peers paused for mass deletes or for pushing this device's own
//! items out of its history; budgets that throttle floods; content the receiver does not keep
//! dropped quietly.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers fail loudly, like the tests themselves"
)]

mod sync_support;

use cy_engine::{SyncFault, SyncReport};
use cy_link::identity::device_tag;
use cy_link::{DeviceId, Identity};
use cy_model::{Hlc, ItemId, Representation, SecretString};
use cy_sync::{Hello, Message, OpBody, PauseReason, Rejection, SignedOp};
use sync_support::{Device, T0, copied, devices, previews, session};

/// The identity of demo device `n` (not the founder) of `device`'s group.
fn identity(device: &Device, n: u8) -> Identity {
    let group = device.engine.sync_group().unwrap();
    Identity::from_seeds(&[n; 32], &[n + 100; 32], group.group_id())
}

fn text(value: &str) -> Vec<Representation> {
    vec![Representation::PlainText(SecretString::from(value))]
}

fn item_id(n: u32) -> ItemId {
    let mut bytes = [0x11; 16];
    bytes[..4].copy_from_slice(&n.to_be_bytes());
    ItemId::from_bytes(bytes)
}

fn stamp(author: &Identity, wall_ms: u64) -> Hlc {
    Hlc::new(wall_ms, 0, device_tag(author.device_id()))
}

/// Signs `body` as operation `seq` of `author`, in `device`'s group, as a frame.
fn op_frame(device: &Device, author: &Identity, seq: u64, body: OpBody) -> Vec<u8> {
    let group = device.engine.sync_group().unwrap();
    let op = SignedOp::sign(author, group.group_id(), seq, body);
    Message::Op(op).encode().to_vec()
}

fn receive(device: &mut Device, peer: DeviceId, frame: &[u8], now: u64) -> SyncReport {
    device.engine.receive_sync(peer, frame, now).unwrap()
}

/// Opens a session from device 1 to device 0 (the hellos are exchanged and answered).
fn connected(count: u8) -> Vec<Device> {
    let mut devices = devices(count, T0);
    sync_support::assert_clean(&session(&mut devices, 0, 1, T0));
    devices
}

#[test]
fn malformed_frames_and_strangers_close_the_session() {
    let mut devices = connected(2);
    let peer = devices[1].id;

    let garbage = receive(&mut devices[0], peer, b"not a sync message", T0);
    let stranger = receive(&mut devices[0], DeviceId([7; 32]), b"", T0);
    let future = Message::Hello(Hello {
        min_version: 9,
        max_version: 9,
        received_seq: 0,
    })
    .encode();
    let version = receive(&mut devices[0], peer, &future, T0);

    assert!(matches!(garbage.fault, Some(SyncFault::Decode(_))));
    assert_eq!(stranger.fault, Some(SyncFault::NotMember));
    assert_eq!(version.fault, Some(SyncFault::Version));
    assert!(garbage.closes_session() && version.closes_session());
}

#[test]
fn forged_forwarded_and_future_operations_close_the_session() {
    let mut devices = connected(3);
    let peer = devices[1].id;
    let author = identity(&devices[0], 1);
    let other = identity(&devices[0], 2);
    let push = |id: u32, at: u64| OpBody::Push {
        id: item_id(id),
        last_used: stamp(&author, at),
        reps: text("demo note"),
    };

    let forwarded = {
        let body = OpBody::Push {
            id: item_id(1),
            last_used: stamp(&other, T0),
            reps: text("demo note"),
        };
        op_frame(&devices[0], &other, 1, body)
    };
    let forwarded = receive(&mut devices[0], peer, &forwarded, T0);
    let ahead = op_frame(&devices[0], &author, 1, push(2, T0 + 60 * 60 * 1000));
    let ahead = receive(&mut devices[0], peer, &ahead, T0);
    let mut forged = op_frame(&devices[0], &author, 1, push(3, T0));
    let last = forged.len() - 1;
    forged[last] ^= 1;
    let forged = receive(&mut devices[0], peer, &forged, T0);

    assert_eq!(forwarded.fault, Some(SyncFault::Forwarded));
    assert_eq!(
        ahead.fault,
        Some(SyncFault::Rejected(Rejection::StampAhead))
    );
    assert!(matches!(
        forged.fault,
        Some(SyncFault::Rejected(_) | SyncFault::Decode(_))
    ));
    assert!(devices[0].engine.is_empty());
}

#[test]
fn many_deletes_in_a_minute_pause_the_peer_until_resumed() {
    let mut devices = connected(2);
    let ids = [devices[0].id, devices[1].id];
    let peer = devices[1].id;
    let author = identity(&devices[0], 1);

    let mut last = SyncReport::default();
    for seq in 1..=21u32 {
        let body = OpBody::Delete {
            id: item_id(seq),
            at: stamp(&author, T0 + u64::from(seq)),
        };
        let frame = op_frame(&devices[0], &author, u64::from(seq), body);
        last = receive(&mut devices[0], peer, &frame, T0 + 1_000);
        if seq < 21 {
            assert!(!last.closes_session(), "closed at {seq}");
        }
    }

    assert_eq!(last.paused, Some(PauseReason::ManyDeletes));
    assert_eq!(
        devices[0].engine.paused_peers(),
        vec![(peer, PauseReason::ManyDeletes)]
    );
    let hello = devices[1].engine.sync_hello(ids[0]).unwrap();
    let refused = receive(&mut devices[0], peer, &hello[0], T0 + 2_000);
    assert_eq!(
        refused.fault,
        Some(SyncFault::Paused(PauseReason::ManyDeletes))
    );
    devices[0].engine.resume_peer(peer);
    assert!(devices[0].engine.paused_peers().is_empty());
    assert!(!receive(&mut devices[0], peer, &hello[0], T0 + 3_000).closes_session());
}

#[test]
fn a_peer_whose_items_push_out_this_devices_own_history_is_paused() {
    let mut devices = connected(2);
    let peer = devices[1].id;
    let author = identity(&devices[0], 1);
    devices[0].set(|s| s.max_items = 50);
    for n in 0..50u64 {
        copied(
            &mut devices[0].engine,
            &format!("own note {n}"),
            T0 + 1_000 + n,
        );
    }

    let mut reports = Vec::new();
    for seq in 1..=6u32 {
        let body = OpBody::Push {
            id: item_id(seq),
            last_used: stamp(&author, T0 + 10_000 + u64::from(seq)),
            reps: text(&format!("remote note {seq}")),
        };
        let frame = op_frame(&devices[0], &author, u64::from(seq), body);
        reports.push(receive(&mut devices[0], peer, &frame, T0 + 20_000));
    }

    assert!(reports[..5].iter().all(|r| r.paused.is_none()));
    assert_eq!(reports[5].paused, Some(PauseReason::EvictsLocalHistory));
    assert_eq!(devices[0].engine.len(), 50);
}

#[test]
fn a_flood_is_throttled_and_arrives_later_through_catch_up() {
    let mut devices = connected(2);
    for n in 0..25u64 {
        copied(
            &mut devices[1].engine,
            &format!("flood note {n}"),
            T0 + 1_000 + n,
        );
    }

    let reports = session(&mut devices, 0, 1, T0 + 2_000);
    let throttled: u32 = reports.iter().map(|r| r.throttled).sum();
    assert!(throttled > 0);
    assert!(devices[0].engine.len() < 25);

    sync_support::assert_clean(&session(&mut devices, 0, 1, T0 + 10 * 60 * 1000));
    assert_eq!(devices[0].engine.len(), 25);
}

#[test]
fn content_this_device_does_not_keep_is_dropped_quietly() {
    let mut devices = connected(2);
    devices[0].set(|s| s.ignore_patterns = vec!["^private".into()]);
    copied(&mut devices[1].engine, "private note", T0 + 1_000);
    copied(&mut devices[1].engine, "public note", T0 + 2_000);

    let reports = session(&mut devices, 0, 1, T0 + 3_000);

    sync_support::assert_clean(&reports);
    assert_eq!(reports.iter().map(|r| r.dropped).sum::<u32>(), 1);
    assert_eq!(previews(&devices[0].engine), ["public note".into()].into());
}
