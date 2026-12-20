//! Clears and soft-deleted items across devices: a clear on one of three devices hides the same
//! items everywhere, what each device lists of them is the same before and after a restart, the
//! list is capped while every hidden item is counted, and live operations about an item that
//! turned sensitive stay on this device.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers fail loudly, like the tests themselves"
)]

mod sync_support;

use std::collections::BTreeSet;

use cy_engine::{HiddenItem, MatchMode, RECENTLY_HIDDEN_LIMIT};
use sync_support::{
    Device, MINUTE, T0, assert_clean, copied, devices, open_session, previews, pump, session, shown,
};

/// Sessions between every pair until nothing changes, a minute apart.
fn settle(devices: &mut [Device], now: &mut u64) {
    for _ in 0..3 {
        *now += MINUTE;
        for a in 0..devices.len() {
            for b in a + 1..devices.len() {
                assert_clean(&session(devices, a, b, *now));
            }
        }
    }
}

fn hidden_previews(hidden: &[HiddenItem]) -> BTreeSet<String> {
    hidden
        .iter()
        .map(|item| item.summary.preview.clone())
        .collect()
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[test]
fn a_clear_on_one_of_three_devices_hides_the_same_items_everywhere() {
    let mut devices = devices(3, T0);
    let mut now = T0;
    for (d, device) in devices.iter_mut().enumerate() {
        for n in 0..8 {
            now += 1_000;
            copied(&mut device.engine, &format!("item {n} from {d}"), now);
        }
    }
    now += 1_000;
    let kept = copied(&mut devices[1].engine, "pinned on 1", now);
    devices[1].engine.set_pinned(kept, true, now + 1).unwrap();
    settle(&mut devices, &mut now);
    let everything = previews(&devices[0].engine);
    assert_eq!(everything.len(), 25);
    for device in &devices {
        assert_eq!(previews(&device.engine), everything);
    }

    now += 1_000;
    assert_eq!(devices[0].engine.clear(true, now).unwrap(), 24);
    settle(&mut devices, &mut now);

    let cleared: BTreeSet<String> = everything
        .iter()
        .filter(|preview| preview.starts_with("item"))
        .cloned()
        .collect();
    let by_first = devices[0].id;
    for (n, device) in devices.iter_mut().enumerate() {
        assert_eq!(
            shown(&device.engine),
            [("pinned on 1".to_owned(), true)].into(),
            "device {n}"
        );
        assert!(
            device
                .engine
                .search("item", MatchMode::Exact, None, 100)
                .is_empty()
        );
        let hidden = device.engine.recently_hidden().unwrap();
        assert_eq!(hidden_previews(&hidden), cleared, "device {n}");
        assert_eq!(device.engine.hidden_count(), 24);
        let by = (n != 0).then_some(by_first);
        assert!(
            hidden.iter().all(|item| item.deleted_by == by),
            "device {n}"
        );
        assert!(hidden.iter().all(|item| item.summary.pin_key.is_none()));

        // What is kept in memory is what the history reads back after a restart.
        device.reopen(now);
        assert_eq!(
            device.engine.recently_hidden().unwrap(),
            hidden,
            "device {n}"
        );
        assert_eq!(device.engine.hidden_count(), 24);
    }

    let restored = devices[2].engine.recently_hidden().unwrap()[0].clone();
    now += 1_000;
    devices[2]
        .engine
        .restore_hidden(restored.summary.id, now)
        .unwrap();
    settle(&mut devices, &mut now);
    for device in &mut devices {
        assert!(previews(&device.engine).contains(&restored.summary.preview));
        assert_eq!(device.engine.hidden_count(), 23);
        assert_eq!(device.engine.recently_hidden().unwrap().len(), 23);
    }
}

#[test]
fn a_cleared_pinned_item_loses_its_letter_while_hidden() {
    let mut devices = devices(1, T0);
    let id = copied(&mut devices[0].engine, "pinned with a letter", T0 + 1_000);
    devices[0].engine.set_pinned(id, true, T0 + 2_000).unwrap();
    assert!(devices[0].engine.list(None, 0, 1)[0].pin_key.is_some());

    devices[0].engine.clear(false, T0 + 3_000).unwrap();

    let hidden = devices[0].engine.recently_hidden().unwrap();
    assert_eq!(hidden.len(), 1);
    assert_eq!(hidden[0].summary.pin_key, None);
    assert!(hidden[0].summary.pinned);
    devices[0].reopen(T0 + 4_000);
    assert_eq!(devices[0].engine.recently_hidden().unwrap(), hidden);
}

#[test]
fn only_the_most_recently_hidden_are_listed_but_all_are_counted() {
    let mut devices = devices(1, T0);
    let engine = &mut devices[0].engine;
    for n in 0..60 {
        copied(engine, &format!("early {n}"), T0 + n);
    }
    assert_eq!(engine.clear(true, T0 + 1_000).unwrap(), 60);
    for n in 0..60 {
        copied(engine, &format!("late {n}"), T0 + 2_000 + n);
    }
    assert_eq!(engine.clear(true, T0 + 3_000).unwrap(), 60);

    let listed = engine.recently_hidden().unwrap();

    assert_eq!(engine.hidden_count(), 120);
    assert_eq!(listed.len(), RECENTLY_HIDDEN_LIMIT);
    let late = |item: &HiddenItem| item.summary.preview.starts_with("late");
    assert!(listed[..40].iter().all(|item| !late(item)));
    assert!(listed[40..].iter().all(late));
    assert!(
        listed
            .windows(2)
            .all(|pair| pair[0].restorable_until_ms <= pair[1].restorable_until_ms)
    );
    devices[0].reopen(T0 + 4_000);
    assert_eq!(devices[0].engine.recently_hidden().unwrap(), listed);
}

#[test]
fn live_operations_about_an_item_that_turned_sensitive_stay_here() {
    let mut devices = devices(2, T0);
    for device in &mut devices {
        device.set(|s| s.detect_sensitive = false);
    }
    copied(&mut devices[0].engine, "warm up", T0 + 500);
    let mut queue = open_session(&mut devices, 0, 1);
    assert_clean(&pump(&mut devices, 0, 1, &mut queue, T0 + 1_000));
    assert_eq!(previews(&devices[1].engine), ["warm up".into()].into());

    copied(&mut devices[0].engine, "4111111111111111", T0 + 2_000);
    devices[0].set(|s| s.detect_sensitive = true);
    copied(&mut devices[0].engine, "4111111111111111", T0 + 3_000);
    let peer = devices[1].id;
    let frames = devices[0].engine.sync_outbox(peer).unwrap();

    assert!(!frames.is_empty(), "the delete still goes out");
    for frame in &frames {
        assert!(!contains(frame, b"4111111111111111"));
        queue.push_back((1, frame.to_vec()));
    }
    assert_clean(&pump(&mut devices, 0, 1, &mut queue, T0 + 4_000));
    assert_eq!(previews(&devices[1].engine), ["warm up".into()].into());
    assert_eq!(devices[0].engine.len(), 2);
}
