use super::{Group, GroupError, MAX_GROUP_BYTES, is_valid_device_name};
use crate::identity::{Identity, NewDevice, device_tag};
use crate::membership::{MAX_CLOCK_AHEAD_MS, MAX_GROUP_MEMBERS, Platform};

const MINUTE_MS: u64 = 60_000;

fn founded() -> (Group, Identity) {
    Group::found(Platform::MacOs, "Demo-Mac", MINUTE_MS).unwrap()
}

/// A new device's identity for `group`, with the key it presents.
fn newcomer(group: &Group) -> (Identity, [u8; 32]) {
    let new = NewDevice::generate().unwrap();
    let key = x25519_dalek::PublicKey::from(new.exchange_secret()).to_bytes();
    (new.into_identity(group.group_id()), key)
}

fn admitted(group: &Group, me: &Identity, now: u64) -> (Group, Identity) {
    let (new, key) = newcomer(group);
    let group = group
        .admit(
            me,
            new.device_id(),
            key,
            &new.dx_cert(),
            Platform::Windows,
            now,
        )
        .unwrap();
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
    let (new, key) = newcomer(&group);

    let grown = group
        .admit(
            &me,
            new.device_id(),
            key,
            &new.dx_cert(),
            Platform::Windows,
            2 * MINUTE_MS,
        )
        .unwrap();

    let members = grown.members();
    assert!(members.is_member(new.device_id()));
    assert_eq!(members.members[&new.device_id()].added_by, me.device_id());
    assert_eq!(
        group
            .admit(
                &me,
                new.device_id(),
                [9; 32],
                &new.dx_cert(),
                Platform::Windows,
                0
            )
            .err(),
        Some(GroupError::BadCertificate)
    );
    assert_eq!(
        grown
            .admit(
                &me,
                new.device_id(),
                key,
                &new.dx_cert(),
                Platform::Windows,
                0
            )
            .err(),
        Some(GroupError::AlreadyMember)
    );
    assert_eq!(
        group
            .admit(
                &new,
                me.device_id(),
                key,
                &new.dx_cert(),
                Platform::Windows,
                0
            )
            .err(),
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
    let (new, key) = newcomer(&group);

    assert_eq!(
        group
            .admit(
                &me,
                new.device_id(),
                key,
                &new.dx_cert(),
                Platform::Linux,
                0
            )
            .err(),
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
        removed
            .admit(
                &me,
                phone.device_id(),
                phone.dx_public(),
                &phone.dx_cert(),
                Platform::Linux,
                0
            )
            .err(),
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

    assert_eq!(damaged.received(2 * MINUTE_MS).events().len(), 2);
    assert_eq!(grown.received(2 * MINUTE_MS), grown);
    let ahead = grown
        .rename(&me, "Later", MINUTE_MS + MAX_CLOCK_AHEAD_MS + 1)
        .unwrap();
    assert_eq!(
        ahead.received(MINUTE_MS).events().len(),
        grown.events().len(),
        "events far ahead of the receiver's clock are dropped"
    );
}

#[test]
fn merging_adds_the_other_devices_events() {
    let (group, me) = founded();
    let (grown, phone) = admitted(&group, &me, 2 * MINUTE_MS);
    let renamed = grown.rename(&phone, "Demo-Phone", 3 * MINUTE_MS).unwrap();

    let merged = grown.merged(renamed.events(), 3 * MINUTE_MS);

    assert_eq!(
        merged.members().members[&phone.device_id()].name.as_deref(),
        Some("Demo-Phone")
    );
}
