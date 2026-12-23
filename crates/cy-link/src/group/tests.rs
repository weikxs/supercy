use cy_model::Hlc;

use super::{Group, GroupError, MAX_EVENTS, MAX_GROUP_BYTES, is_valid_device_name};
use crate::identity::{Identity, NewDevice, device_tag};
use crate::membership::{
    MAX_CLOCK_AHEAD_MS, MAX_EVENTS_PER_AUTHOR, MAX_GROUP_MEMBERS, MemberEvent, MemberKind,
    Newcomer, Platform, REMOVE_RESERVE_EVENTS, sign_event,
};

const MINUTE_MS: u64 = 60_000;

fn founded() -> (Group, Identity) {
    Group::found(Platform::MacOs, "Demo-Mac", MINUTE_MS).unwrap()
}

/// A new device's identity for `group`.
fn newcomer(group: &Group) -> Identity {
    NewDevice::generate()
        .unwrap()
        .into_identity(group.group_id())
}

/// What `new` presents to be admitted to `group` by `by`.
fn consent(new: &Identity, group: &Group, by: &Identity) -> Newcomer {
    Newcomer::consenting(
        new,
        group.group_id(),
        by.device_id(),
        [7; 32],
        Platform::Windows,
    )
}

fn admitted(group: &Group, me: &Identity, now: u64) -> (Group, Identity) {
    let new = newcomer(group);
    let group = group.admit(me, &consent(&new, group, me), now).unwrap();
    (group, new)
}

#[test]
fn founding_a_group_makes_this_device_its_first_member() {
    let (group, me) = founded();

    let members = group.members();
    assert_eq!(group.founder(), me.device_id());
    assert_eq!(members.founder, me.device_id());
    assert_eq!(
        members.members[&me.device_id()].name.as_deref(),
        Some("Demo-Mac")
    );
    assert!(
        group
            .events()
            .iter()
            .all(|e| e.stamp.device() == device_tag(me.device_id()))
    );
    assert_eq!(
        Group::found(Platform::MacOs, " ", 0).err(),
        Some(GroupError::BadName)
    );
}

#[test]
fn a_member_admits_a_new_device_whose_certificate_matches_its_key() {
    let (group, me) = founded();
    let new = newcomer(&group);
    let (_, other) = admitted(&group, &me, 2 * MINUTE_MS);

    let grown = group
        .admit(&me, &consent(&new, &group, &me), 2 * MINUTE_MS)
        .unwrap();

    let members = grown.members();
    assert!(members.is_member(new.device_id()));
    assert_eq!(members.members[&new.device_id()].added_by, me.device_id());
    let wrong_key = Newcomer {
        dx_public: [9; 32],
        ..consent(&new, &group, &me)
    };
    assert_eq!(
        group.admit(&me, &wrong_key, 0).err(),
        Some(GroupError::BadCertificate)
    );
    assert_eq!(
        group.admit(&me, &consent(&new, &group, &other), 0).err(),
        Some(GroupError::BadCertificate),
        "the consent names another device as the one admitting it"
    );
    let other_nonce = Newcomer {
        nonce: [8; 32],
        ..consent(&new, &group, &me)
    };
    assert_eq!(
        group.admit(&me, &other_nonce, 0).err(),
        Some(GroupError::BadCertificate),
        "the consent is bound to its nonce"
    );
    assert_eq!(
        grown.admit(&me, &consent(&new, &group, &me), 0).err(),
        Some(GroupError::AlreadyMember)
    );
    assert_eq!(
        group.admit(&new, &consent(&me, &group, &new), 0).err(),
        Some(GroupError::NotAMember),
        "only a member admits"
    );
}

#[test]
fn a_full_group_admits_nobody() {
    let (mut group, me) = founded();
    for n in 1..MAX_GROUP_MEMBERS {
        group = admitted(&group, &me, MINUTE_MS + u64::try_from(n).unwrap()).0;
    }
    let new = newcomer(&group);

    assert_eq!(
        group.admit(&me, &consent(&new, &group, &me), 0).err(),
        Some(GroupError::Full)
    );
}

#[test]
fn removal_is_permanent_and_a_removed_device_is_never_admitted_again() {
    let (group, me) = founded();
    let (group, phone) = admitted(&group, &me, 2 * MINUTE_MS);

    let removed = group.remove(&me, phone.device_id(), 3 * MINUTE_MS).unwrap();

    let members = removed.members();
    assert!(members.is_removed(phone.device_id()));
    assert_eq!(
        members
            .removed_by(phone.device_id())
            .into_iter()
            .collect::<Vec<_>>(),
        vec![me.device_id()]
    );
    assert_eq!(
        removed.remove(&me, phone.device_id(), 0).err(),
        Some(GroupError::Removed)
    );
    assert_eq!(
        removed.admit(&me, &consent(&phone, &group, &me), 0).err(),
        Some(GroupError::Removed)
    );
    assert_eq!(
        removed.rename(&phone, "Demo-Phone", 0).err(),
        Some(GroupError::NotAMember)
    );
    let stranger = Identity::generate(group.group_id()).unwrap();
    assert_eq!(
        group.remove(&me, stranger.device_id(), 0).err(),
        Some(GroupError::NotAMember)
    );
    assert_eq!(
        group.remove(&stranger, me.device_id(), 0).err(),
        Some(GroupError::NotAMember)
    );
}

#[test]
fn a_member_confirms_a_device_added_by_a_removed_device() {
    let (group, me) = founded();
    let (group, laptop) = admitted(&group, &me, 2 * MINUTE_MS);
    let (group, phone) = admitted(&group, &laptop, 3 * MINUTE_MS);
    let group = group
        .remove(&me, laptop.device_id(), 4 * MINUTE_MS)
        .unwrap();
    assert!(group.members().is_quarantined(phone.device_id()));
    assert_eq!(
        group.confirm(&phone, phone.device_id(), 0).err(),
        Some(GroupError::NotAMember),
        "a quarantined device cannot confirm itself"
    );

    let confirmed = group
        .confirm(&me, phone.device_id(), 5 * MINUTE_MS)
        .unwrap();

    assert!(confirmed.members().is_member(phone.device_id()));
    assert_eq!(
        confirmed.confirm(&me, phone.device_id(), 0).err(),
        Some(GroupError::NotAMember)
    );
}

#[test]
fn renaming_signs_a_new_name_later_than_everything_known() {
    let (group, me) = founded();

    let renamed = group.rename(&me, "办公室电脑", 0).unwrap();

    assert_eq!(
        renamed.members().members[&me.device_id()].name.as_deref(),
        Some("办公室电脑")
    );
    let last = renamed.events().last().unwrap().stamp;
    assert!(
        group.events().iter().all(|e| e.stamp < last),
        "stamped after the rest"
    );
    assert_eq!(group.rename(&me, "", 0).err(), Some(GroupError::BadName));
}

#[test]
fn names_have_one_to_thirty_two_characters_without_surrounding_spaces() {
    assert!(is_valid_device_name("Demo-PC"));
    assert!(is_valid_device_name(&"字".repeat(32)));
    assert!(!is_valid_device_name(&"字".repeat(33)));
    assert!(!is_valid_device_name(" Demo"));
    assert!(!is_valid_device_name("Demo\n"));
    assert!(!is_valid_device_name("De\u{7}mo"));
    assert!(!is_valid_device_name("\u{202E}caM-omeD"));
    assert!(!is_valid_device_name("Demo\u{2066}PC"));
    assert!(!is_valid_device_name("Demo\u{200F}"));
}

/// `count` confirmations of `me` signed by `author`, stamped after everything in `group`.
fn confirmations(group: &Group, author: &Identity, count: usize, first: u64) -> Vec<MemberEvent> {
    (0..count)
        .map(|n| {
            let stamp = Hlc::new(
                first + u64::try_from(n).unwrap(),
                0,
                device_tag(author.device_id()),
            );
            let kind = MemberKind::Confirm {
                device: group.founder(),
            };
            sign_event(author, group.group_id(), kind, stamp)
        })
        .collect()
}

#[test]
fn a_group_at_its_limits_is_stored_and_read_back_and_still_takes_a_removal() {
    let (mut group, me) = founded();
    let mut devices = Vec::new();
    for n in 1..MAX_GROUP_MEMBERS {
        let (grown, device) = admitted(&group, &me, MINUTE_MS + u64::try_from(n).unwrap());
        group = grown;
        devices.push(device);
    }
    // Every device but the last signs as many events as it may, until only the room kept for removals is
    // left.
    let room = MAX_EVENTS - REMOVE_RESERVE_EVENTS;
    let mut flood = Vec::new();
    for author in std::iter::once(&me).chain(&devices[..devices.len() - 1]) {
        let signed = group
            .events()
            .iter()
            .filter(|e| e.author == author.device_id())
            .count();
        let left = room - group.events().len() - flood.len();
        let count = (MAX_EVENTS_PER_AUTHOR - signed).min(left);
        flood.extend(confirmations(&group, author, count, 2 * MINUTE_MS));
    }
    let now = 3 * MINUTE_MS;

    let full = group.merged(&flood, now).unwrap();

    assert_eq!(full.events().len(), room);
    let bytes = full.to_bytes();
    assert!(bytes.len() < MAX_GROUP_BYTES);
    assert_eq!(Group::from_bytes(&bytes).unwrap(), full);
    assert_eq!(full.received(now).unwrap(), full);
    let last = devices.last().unwrap();
    let one_more = confirmations(&group, last, 1, 2 * MINUTE_MS);
    assert_eq!(
        full.merged(&one_more, now).err(),
        Some(GroupError::TooLarge)
    );
    let renamed = full.rename(&me, "Renamed", now).unwrap();
    assert_eq!(
        renamed.events().len(),
        room,
        "a new name replaces the old one"
    );

    let removed = full.remove(&me, devices[0].device_id(), now).unwrap();

    assert!(removed.members().is_removed(devices[0].device_id()));
    let removal = removed.events().last().unwrap().clone();
    let elsewhere = full.merged(std::slice::from_ref(&removal), now).unwrap();
    assert!(elsewhere.members().is_removed(devices[0].device_id()));
    assert!(Group::from_bytes(&removed.to_bytes()).is_ok());
}

#[test]
fn a_device_cannot_sign_more_events_than_allowed() {
    let (group, me) = founded();
    let (group, phone) = admitted(&group, &me, 2 * MINUTE_MS);
    let flood = confirmations(&group, &phone, MAX_EVENTS_PER_AUTHOR + 10, 3 * MINUTE_MS);

    let merged = group.merged(&flood, 4 * MINUTE_MS).unwrap();

    let by_phone = merged
        .events()
        .iter()
        .filter(|e| e.author == phone.device_id())
        .count();
    assert_eq!(by_phone, MAX_EVENTS_PER_AUTHOR);
    assert!(merged.rename(&phone, "Demo-Phone", 4 * MINUTE_MS).is_ok());
}

#[test]
fn a_group_survives_storage_without_showing_its_key() {
    let (group, me) = founded();
    let (group, _) = admitted(&group, &me, 2 * MINUTE_MS);

    let restored = Group::from_bytes(&group.to_bytes()).unwrap();

    assert_eq!(restored, group);
    assert_eq!(restored.tag_key(), group.tag_key());
    let debug = format!("{group:?}");
    assert!(debug.contains("Group"), "{debug}");
    assert!(
        !debug.contains(&format!("{:?}", group.tag_key())),
        "{debug}"
    );
}

#[test]
fn damaged_or_oversized_group_data_is_refused() {
    let (group, _) = founded();
    let bytes = group.to_bytes();

    assert_eq!(Group::from_bytes(b"").err(), Some(GroupError::Damaged));
    assert_eq!(
        Group::from_bytes(&bytes[..bytes.len() - 3]).err(),
        Some(GroupError::Damaged)
    );
    assert_eq!(
        Group::from_bytes(&vec![0u8; MAX_GROUP_BYTES + 1]).err(),
        Some(GroupError::Damaged)
    );
    let mut not_a_map = Vec::new();
    ciborium::ser::into_writer(&ciborium::Value::Integer(7.into()), &mut not_a_map).unwrap();
    assert_eq!(
        Group::from_bytes(&not_a_map).err(),
        Some(GroupError::Damaged)
    );
}

#[test]
fn a_received_group_keeps_only_valid_events() {
    let (group, me) = founded();
    let (grown, _) = admitted(&group, &me, 2 * MINUTE_MS);
    let mut tampered = grown.events().to_vec();
    tampered[2].signature[0] ^= 1;
    let damaged = Group {
        events: tampered,
        ..grown.clone()
    };

    assert_eq!(damaged.received(2 * MINUTE_MS).unwrap().events().len(), 2);
    assert_eq!(grown.received(2 * MINUTE_MS).unwrap(), grown);
    let ahead = grown
        .rename(&me, "Later", MINUTE_MS + MAX_CLOCK_AHEAD_MS + 1)
        .unwrap();
    let later = ahead.events().last().unwrap();
    assert!(
        !ahead.received(MINUTE_MS).unwrap().events().contains(later),
        "events far ahead of the receiver's clock are dropped"
    );
}

#[test]
fn merging_adds_the_other_devices_events() {
    let (group, me) = founded();
    let (grown, phone) = admitted(&group, &me, 2 * MINUTE_MS);
    let renamed = grown.rename(&phone, "Demo-Phone", 3 * MINUTE_MS).unwrap();

    let merged = grown.merged(renamed.events(), 3 * MINUTE_MS).unwrap();

    assert_eq!(
        merged.members().members[&phone.device_id()].name.as_deref(),
        Some("Demo-Phone")
    );
}

#[test]
fn a_group_a_member_filled_with_its_own_devices_takes_new_devices_once_they_are_removed() {
    let (group, me) = founded();
    let (mut group, rogue) = admitted(&group, &me, 2 * MINUTE_MS);
    let mut sybils = Vec::new();
    for n in 0..MAX_GROUP_MEMBERS - 2 {
        let at = 3 * MINUTE_MS + u64::try_from(n).unwrap();
        let (grown, sybil) = admitted(&group, &rogue, at);
        group = grown;
        sybils.push(sybil);
    }
    let new = newcomer(&group);
    assert!(group.members().is_full());
    assert_eq!(
        group
            .admit(&me, &consent(&new, &group, &me), 4 * MINUTE_MS)
            .err(),
        Some(GroupError::Full)
    );

    let mut cleaned = group.remove(&me, rogue.device_id(), 5 * MINUTE_MS).unwrap();
    assert_eq!(cleaned.members().quarantined.len(), sybils.len());
    for sybil in &sybils {
        cleaned = cleaned
            .remove(&me, sybil.device_id(), 5 * MINUTE_MS)
            .unwrap();
    }

    let members = cleaned.members();
    assert_eq!(members.members.len(), 1);
    assert!(members.quarantined.is_empty() && !members.is_full());
    let grown = cleaned
        .admit(&me, &consent(&new, &cleaned, &me), 6 * MINUTE_MS)
        .unwrap();
    assert!(grown.members().is_member(new.device_id()));
    assert_eq!(
        Group::from_bytes(&grown.to_bytes()).unwrap(),
        grown,
        "the cleaned group is stored and read back"
    );
}
