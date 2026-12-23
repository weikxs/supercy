//! History sync between engines: items, uses, pins, deletes and clears travel; soft deletes can
//! be restored; never-synced items never leave; state survives a restart. Engines exchange
//! frames directly, without a network.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers fail loudly, like the tests themselves"
)]

mod sync_support;

use cy_engine::{EngineError, ImageOrigin, IngestOutcome, MatchMode, OwnImage};
use cy_model::{ImageFormat, PNG_SIGNATURE};
use cy_sync::{CatchUpRequest, Message};
use sync_support::{
    MINUTE, T0, assert_clean, bare_device, copied, copy, devices, group, open_session, previews,
    pump, session, shown,
};

#[test]
fn an_item_copied_on_one_device_arrives_on_the_other() {
    let mut devices = devices(2, T0);
    let id = copied(&mut devices[0].engine, "Hello from Supercy", T0 + 1_000);

    let reports = session(&mut devices, 0, 1, T0 + 2_000);

    assert_clean(&reports);
    assert!(reports.iter().any(|r| r.added.contains(&id)));
    let listed = devices[1].engine.list(None, 0, 10);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, id);
    assert_eq!(listed[0].preview, "Hello from Supercy");
    assert_eq!(listed[0].source, None);
    assert!(!listed[0].pinned);
}

#[test]
fn the_same_content_copied_on_both_devices_stays_one_item_and_pins_follow() {
    let mut devices = devices(2, T0);
    let on_a = copied(&mut devices[0].engine, "same text", T0 + 1_000);
    let on_b = copied(&mut devices[1].engine, "same text", T0 + 2_000);
    assert_ne!(on_a, on_b);
    assert_clean(&session(&mut devices, 0, 1, T0 + 3_000));

    devices[0]
        .engine
        .set_pinned(on_a, true, T0 + 4_000)
        .unwrap();
    assert_clean(&session(&mut devices, 0, 1, T0 + 5_000));

    for device in &devices {
        assert_eq!(
            shown(&device.engine),
            [("same text".to_owned(), true)].into()
        );
    }
    let pinned_on_b = devices[1].engine.list(None, 0, 10);
    assert_eq!(pinned_on_b[0].id, on_b);
    assert_eq!(pinned_on_b[0].pin_key, None);
}

#[test]
fn uses_move_items_up_on_the_other_device() {
    let mut devices = devices(2, T0);
    let older = copied(&mut devices[0].engine, "older", T0 + 1_000);
    copied(&mut devices[0].engine, "newer", T0 + 2_000);
    assert_clean(&session(&mut devices, 0, 1, T0 + 3_000));

    devices[0].engine.mark_used(older, T0 + 4_000).unwrap();
    assert_clean(&session(&mut devices, 0, 1, T0 + 5_000));

    assert_eq!(devices[1].engine.list(None, 0, 10)[0].preview, "older");
}

#[test]
fn a_delete_soft_deletes_on_every_device_and_a_restore_brings_it_back() {
    let mut devices = devices(2, T0);
    let id = copied(&mut devices[0].engine, "deleted later", T0 + 1_000);
    assert_clean(&session(&mut devices, 0, 1, T0 + 2_000));

    assert!(devices[0].engine.delete(id, T0 + 2_500).unwrap());
    let own = devices[0].engine.recently_hidden().unwrap();
    assert_eq!(own.len(), 1);
    assert_eq!(own[0].deleted_by, None);
    assert_clean(&session(&mut devices, 0, 1, T0 + 3_000));

    assert!(devices[1].engine.is_empty());
    let hidden = devices[1].engine.recently_hidden().unwrap();
    assert_eq!(hidden.len(), 1);
    assert_eq!(hidden[0].summary.preview, "deleted later");
    assert_eq!(hidden[0].deleted_by, Some(devices[0].id));
    assert!(hidden[0].restorable_until_ms > T0 + 6 * 24 * 60 * MINUTE);
    assert!(
        devices[1]
            .engine
            .search("deleted", MatchMode::Exact, None, 10)
            .is_empty()
    );

    devices[1].engine.restore_hidden(id, T0 + 4_000).unwrap();
    assert_eq!(
        previews(&devices[1].engine),
        ["deleted later".into()].into()
    );
    assert_clean(&session(&mut devices, 0, 1, T0 + 5_000));
    assert_eq!(
        previews(&devices[0].engine),
        ["deleted later".into()].into()
    );
    assert!(matches!(
        devices[0].engine.restore_hidden(id, T0 + 6_000),
        Err(EngineError::NotFound)
    ));
}

#[test]
fn copying_a_soft_deleted_item_again_shows_it_again() {
    let mut devices = devices(2, T0);
    let id = copied(&mut devices[0].engine, "copied twice", T0 + 1_000);
    devices[0].engine.delete(id, T0 + 1_500).unwrap();
    assert!(devices[0].engine.is_empty());

    assert_eq!(
        copied(&mut devices[0].engine, "copied twice", T0 + 2_000),
        id
    );
    assert_clean(&session(&mut devices, 0, 1, T0 + 3_000));

    for device in &devices {
        assert_eq!(previews(&device.engine), ["copied twice".into()].into());
    }
}

#[test]
fn a_clear_hides_unpinned_items_everywhere_and_keeps_pins() {
    let mut devices = devices(2, T0);
    copied(&mut devices[0].engine, "cleared", T0 + 1_000);
    let kept = copied(&mut devices[0].engine, "pinned", T0 + 2_000);
    devices[0]
        .engine
        .set_pinned(kept, true, T0 + 3_000)
        .unwrap();
    assert_clean(&session(&mut devices, 0, 1, T0 + 4_000));

    assert_eq!(devices[0].engine.clear(true, T0 + 4_500).unwrap(), 1);
    assert_clean(&session(&mut devices, 0, 1, T0 + 5_000));

    for device in &devices {
        assert_eq!(shown(&device.engine), [("pinned".to_owned(), true)].into());
    }
    assert_eq!(devices[1].engine.recently_hidden().unwrap().len(), 1);
}

#[test]
fn a_full_clear_deletes_pinned_items_on_the_other_devices_too() {
    let mut devices = devices(2, T0);
    let pinned = copied(&mut devices[0].engine, "pinned", T0 + 1_000);
    devices[0]
        .engine
        .set_pinned(pinned, true, T0 + 2_000)
        .unwrap();
    assert_clean(&session(&mut devices, 0, 1, T0 + 3_000));

    devices[0].engine.clear(false, T0 + 3_500).unwrap();
    assert_clean(&session(&mut devices, 0, 1, T0 + 4_000));

    assert!(devices[1].engine.is_empty());
}

#[test]
fn clears_stay_local_when_clear_sync_is_off() {
    let mut devices = devices(2, T0);
    copied(&mut devices[0].engine, "kept on b", T0 + 1_000);
    assert_clean(&session(&mut devices, 0, 1, T0 + 2_000));
    devices[0].set(|s| s.sync_clear = false);

    devices[0].engine.clear(true, T0 + 2_500).unwrap();
    assert_clean(&session(&mut devices, 0, 1, T0 + 3_000));

    assert!(devices[0].engine.is_empty());
    assert_eq!(previews(&devices[1].engine), ["kept on b".into()].into());
}

#[test]
fn sensitive_paused_and_unsynced_copies_never_leave_the_device() {
    let mut devices = devices(2, T0);
    copied(&mut devices[0].engine, "4111111111111111", T0 + 1_000);
    devices[0].engine.pause(Some(T0 + 10_000));
    let screenshot = devices[0].engine.ingest_image(png(64), T0 + 2_000).unwrap();
    assert!(matches!(screenshot.outcome, IngestOutcome::Stored { .. }));
    devices[0].engine.resume();
    devices[0].set(|s| s.sync_paused = true);
    copied(
        &mut devices[0].engine,
        "copied while sync paused",
        T0 + 3_000,
    );
    devices[0].set(|s| s.sync_paused = false);
    let synced = copied(&mut devices[0].engine, "synced", T0 + 4_000);

    let reports = session(&mut devices, 0, 1, T0 + 5_000);
    let frames: Vec<Vec<u8>> = reports
        .iter()
        .flat_map(|report| report.replies.iter().map(|frame| frame.to_vec()))
        .collect();

    assert_clean(&reports);
    assert!(contains(&frames.concat(), b"synced"));
    assert_eq!(previews(&devices[1].engine), ["synced".into()].into());
    assert_eq!(devices[1].engine.list(None, 0, 10)[0].id, synced);
    for frame in frames {
        assert!(!contains(&frame, b"4111111111111111"));
        assert!(!contains(&frame, b"while sync paused"));
    }
}

#[test]
fn an_item_that_turns_sensitive_is_deleted_on_the_other_devices() {
    let mut devices = devices(2, T0);
    for device in &mut devices {
        device.set(|s| s.detect_sensitive = false);
    }
    copied(&mut devices[0].engine, "4111111111111111", T0 + 1_000);
    assert_clean(&session(&mut devices, 0, 1, T0 + 2_000));
    assert_eq!(devices[1].engine.len(), 1);

    devices[0].set(|s| s.detect_sensitive = true);
    copied(&mut devices[0].engine, "4111111111111111", T0 + 3_000);
    assert_clean(&session(&mut devices, 0, 1, T0 + 4_000));

    assert_eq!(devices[0].engine.len(), 1);
    assert!(devices[1].engine.is_empty());
}

#[test]
fn an_item_that_turned_sensitive_and_expired_is_not_sent_again_in_catch_up() {
    let mut devices = devices(2, T0);
    let peer = devices[1].id;
    devices[0].set(|s| s.detect_sensitive = false);
    copied(&mut devices[0].engine, "4111111111111111", T0 + 1_000);
    devices[0].set(|s| s.detect_sensitive = true);
    copied(&mut devices[0].engine, "4111111111111111", T0 + 2_000);
    // The sensitive item expires; its row, with its never-sync mark, goes.
    devices[0].engine.tick(T0 + 10 * MINUTE).unwrap();
    assert!(devices[0].engine.is_empty());
    let request = Message::CatchUpRequest(CatchUpRequest { after_seq: 0 })
        .encode()
        .to_vec();

    let report = devices[0]
        .engine
        .receive_sync(peer, &request, T0 + 11 * MINUTE)
        .unwrap();

    assert!(!report.closes_session());
    assert!(!report.replies.is_empty());
    for frame in &report.replies {
        assert!(!contains(frame, b"4111111111111111"));
    }
}

#[test]
fn a_large_image_travels_in_chunks() {
    let mut devices = devices(2, T0);
    let image = png(1_500_000);
    let report = devices[0].engine.ingest_image(image, T0 + 1_000).unwrap();
    assert!(matches!(report.outcome, IngestOutcome::Stored { .. }));

    let reports = session(&mut devices, 0, 1, T0 + 2_000);

    assert_clean(&reports);
    let listed = devices[1].engine.list(None, 0, 10);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].image_size, Some((2, 3)));
}

#[test]
fn state_survives_a_restart_and_nothing_arrives_twice() {
    let mut devices = devices(2, T0);
    copied(&mut devices[0].engine, "before restart", T0 + 1_000);
    assert_clean(&session(&mut devices, 0, 1, T0 + 2_000));

    devices[0].reopen(T0 + 3_000);
    devices[1].reopen(T0 + 3_000);
    assert!(devices[0].engine.is_sync_set_up());
    assert_eq!(devices[0].engine.sync_device(), Some(devices[0].id));
    copied(&mut devices[0].engine, "after restart", T0 + 4_000);
    let reports = session(&mut devices, 0, 1, T0 + 5_000);

    assert_clean(&reports);
    let added: usize = reports.iter().map(|r| r.added.len()).sum();
    assert_eq!(added, 1);
    assert_eq!(
        previews(&devices[1].engine),
        ["before restart".into(), "after restart".into()].into()
    );
}

#[test]
fn a_missing_operation_is_fetched_with_a_catch_up_request() {
    let mut devices = devices(2, T0);
    let ids = [devices[0].id, devices[1].id];
    let mut queue = open_session(&mut devices, 0, 1);
    assert_clean(&pump(&mut devices, 0, 1, &mut queue, T0 + 1_000));
    copied(&mut devices[0].engine, "first", T0 + 2_000);
    copied(&mut devices[0].engine, "second", T0 + 3_000);

    let live = devices[0].engine.sync_outbox(ids[1]).unwrap();
    assert_eq!(live.len(), 2);
    let report = devices[1]
        .engine
        .receive_sync(ids[0], &live[1], T0 + 4_000)
        .unwrap();
    assert!(report.added.is_empty());
    assert_eq!(report.replies.len(), 1);
    let mut queue = sync_support::Queue::new();
    queue.push_back((0, report.replies[0].to_vec()));
    assert_clean(&pump(&mut devices, 0, 1, &mut queue, T0 + 5_000));

    assert_eq!(
        previews(&devices[1].engine),
        ["first".into(), "second".into()].into()
    );
}

#[test]
fn sync_set_up_needs_a_member_and_leaving_forgets_everything() {
    let (group, identities) = group(2, T0);
    let (other_group, mut others) = sync_support::group(1, T0);
    let (dir, keys, mut engine) = bare_device(T0);
    assert!(!engine.is_sync_set_up());
    assert!(engine.sync_identity().is_none() && engine.tag_keys().is_none());
    assert!(matches!(
        engine.set_up_sync(&keys, others.remove(0), group.clone(), T0),
        Err(EngineError::NotAGroupMember)
    ));
    assert!(matches!(
        engine.set_sync_group(group.clone()),
        Err(EngineError::SyncNotSetUp)
    ));
    let me = identities.into_iter().next().unwrap();
    engine.set_up_sync(&keys, me, group.clone(), T0).unwrap();

    assert!(matches!(
        engine.set_sync_group(other_group),
        Err(EngineError::NotAGroupMember)
    ));
    engine.set_sync_group(group.clone()).unwrap();
    assert_eq!(engine.sync_group().unwrap().group_id(), group.group_id());
    let ring = engine.tag_keys().unwrap().clone();
    engine.set_tag_keys(ring).unwrap();
    let network = cy_link::session::NetworkId([9; 32]);
    let approved = engine.approved_networks().unwrap().approving(network);
    engine.set_approved_networks(approved).unwrap();
    assert!(engine.network_key().is_some());
    drop(engine);

    let mut engine = cy_engine::Engine::open(dir.path(), &keys, T0).unwrap();
    assert!(engine.approved_networks().unwrap().contains(network));
    engine.forget_sync(&keys).unwrap();
    assert!(!engine.is_sync_set_up());
    drop(engine);
    let engine = cy_engine::Engine::open(dir.path(), &keys, T0).unwrap();
    assert!(!engine.is_sync_set_up());
}

#[test]
fn soft_deleted_items_are_purged_after_seven_days() {
    let mut devices = devices(2, T0);
    let id = copied(&mut devices[0].engine, "purged", T0 + 1_000);
    devices[0].engine.delete(id, T0 + 1_500).unwrap();
    let due = devices[0].engine.tick(T0 + 2_000).unwrap().unwrap();
    assert!(due > T0 + 6 * 24 * 60 * MINUTE);

    devices[0].engine.tick(due).unwrap();

    assert!(devices[0].engine.recently_hidden().unwrap().is_empty());
    assert!(matches!(
        devices[0].engine.restore_hidden(id, due),
        Err(EngineError::NotFound)
    ));
    let later = due + MINUTE;
    copied(&mut devices[0].engine, "after the purge", later);
    assert_clean(&session(&mut devices, 0, 1, later + 1_000));
    assert_eq!(
        previews(&devices[1].engine),
        ["after the purge".into()].into()
    );
}

#[test]
fn copies_while_sync_is_off_are_never_synced_and_nothing_is_received() {
    let mut devices = devices(2, T0);
    let ids = [devices[0].id, devices[1].id];
    devices[0].set(|s| s.sync_enabled = false);
    copied(&mut devices[0].engine, "while off", T0 + 1_000);
    devices[0].set(|s| s.sync_enabled = true);
    devices[1].set(|s| s.sync_enabled = false);

    let hello = devices[0].engine.sync_hello(ids[1]).unwrap();
    let report = devices[1]
        .engine
        .receive_sync(ids[0], &hello[0], T0 + 2_000)
        .unwrap();
    assert_eq!(report.fault, Some(cy_engine::SyncFault::NotRunning));
    assert!(devices[1].engine.sync_outbox(ids[0]).unwrap().is_empty());

    devices[1].set(|s| s.sync_enabled = true);
    assert_clean(&session(&mut devices, 0, 1, T0 + 3_000));
    assert!(devices[1].engine.is_empty());
}

/// A small PNG header of 2 × 3 pixels padded to `size` bytes.
fn png(size: usize) -> OwnImage {
    let mut bytes = PNG_SIGNATURE.to_vec();
    bytes.extend_from_slice(&[0, 0, 0, 13]);
    bytes.extend_from_slice(b"IHDR");
    bytes.extend_from_slice(&2u32.to_be_bytes());
    bytes.extend_from_slice(&3u32.to_be_bytes());
    bytes.resize(size, 7);
    OwnImage {
        format: ImageFormat::Png,
        bytes,
        width: 2,
        height: 3,
        thumbnail: None,
        origin: ImageOrigin::Screenshot,
        annotation: None,
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[test]
fn a_copy_snapshot_helper_is_plain_text() {
    assert_eq!(copy("demo", T0).entries.len(), 1);
}
