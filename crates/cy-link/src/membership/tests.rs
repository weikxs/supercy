use cy_model::{DeviceTag, Hlc};
use proptest::prelude::*;

use super::{
    MAX_CLOCK_AHEAD_MS, MAX_EVENTS_PER_AUTHOR, MAX_GROUP_MEMBERS, MAX_OTHER_BYTES,
    MAX_OTHER_PER_AUTHOR, MemberEvent, MemberKind, Platform, event_hash, membership, sign_event,
    verify_event,
};
use crate::group::GroupId;
use crate::identity::{DeviceId, Identity};

const GROUP: [u8; 16] = [0x42; 16];
const NOW: u64 = 1_000_000;

/// Merges into a group founded by device 1; the tests stay within the limits.
fn merge_events(
    group: &GroupId,
    ours: &[MemberEvent],
    theirs: &[MemberEvent],
    now: u64,
) -> Vec<MemberEvent> {
    super::merge_events(group, device(1).device_id(), ours, theirs, now).unwrap()
}

fn device(n: u8) -> Identity {
    Identity::from_seeds(&[n; 32], &[n.wrapping_add(100); 32], &GROUP)
}

fn at(wall_ms: u64) -> Hlc {
    Hlc::new(wall_ms, 0, DeviceTag([0; 8]))
}

fn join(author: &Identity, joined: &Identity, wall_ms: u64) -> MemberEvent {
    sign_event(
        author,
        &GROUP,
        MemberKind::Join {
            device: joined.device_id(),
            dx_public: joined.dx_public(),
            dx_cert: joined.dx_cert(),
            platform: Platform::MacOs,
        },
        at(wall_ms),
    )
}

/// A removal of `removed` naming the first of its joins in `known`, as its author saw them (an empty
/// reference when it saw none).
fn remove(
    known: &[MemberEvent],
    author: &Identity,
    removed: &Identity,
    wall_ms: u64,
) -> MemberEvent {
    let join = known
        .iter()
        .find(|e| matches!(&e.kind, MemberKind::Join { device, .. } if *device == removed.device_id()))
        .map_or([0; 32], event_hash);
    removal(author, removed, join, wall_ms)
}

fn removal(author: &Identity, removed: &Identity, join: [u8; 32], wall_ms: u64) -> MemberEvent {
    let kind = MemberKind::Remove {
        device: removed.device_id(),
        join,
    };
    sign_event(author, &GROUP, kind, at(wall_ms))
}

fn confirm(author: &Identity, confirmed: &Identity, wall_ms: u64) -> MemberEvent {
    let kind = MemberKind::Confirm {
        device: confirmed.device_id(),
    };
    sign_event(author, &GROUP, kind, at(wall_ms))
}

fn rename(author: &Identity, renamed: &Identity, name: &str, wall_ms: u64) -> MemberEvent {
    let kind = MemberKind::Rename {
        device: renamed.device_id(),
        name: name.to_owned(),
    };
    sign_event(author, &GROUP, kind, at(wall_ms))
}

/// Members of device 1's group after receiving `events` from another device, which drops invalid ones.
fn members(events: &[MemberEvent]) -> Vec<DeviceId> {
    membership(
        device(1).device_id(),
        &merge_events(&GROUP, &[], events, NOW),
    )
    .members
    .keys()
    .copied()
    .collect()
}

fn ids(devices: &[&Identity]) -> Vec<DeviceId> {
    let mut ids: Vec<DeviceId> = devices.iter().map(|d| d.device_id()).collect();
    ids.sort();
    ids
}

fn table(events: &[MemberEvent]) -> super::Membership {
    membership(device(1).device_id(), events)
}

#[test]
fn the_founder_joins_itself_and_names_itself() {
    let a = device(1);

    let result = table(&[join(&a, &a, 1), rename(&a, &a, "Demo-Mac", 2)]);

    assert_eq!(result.founder, a.device_id());
    let member = &result.members[&a.device_id()];
    assert_eq!(member.name.as_deref(), Some("Demo-Mac"));
    assert_eq!(member.added_by, a.device_id());
    assert_eq!(member.vouched_by, None);
    assert_eq!(member.dx_public, a.dx_public());
    assert_eq!(member.platform, Platform::MacOs);
}

#[test]
fn members_add_members() {
    let (a, b, c) = (device(1), device(2), device(3));

    let result = table(&[join(&a, &a, 1), join(&a, &b, 2), join(&b, &c, 3)]);

    assert_eq!(
        result.members.keys().copied().collect::<Vec<_>>(),
        ids(&[&a, &b, &c])
    );
    let added = &result.members[&c.device_id()];
    assert_eq!(added.added_by, b.device_id());
    assert_eq!(added.vouched_by, Some(b.device_id()));
    assert_eq!(added.joined_at, at(3));
}

#[test]
fn only_the_pinned_founder_founds_the_group_even_with_an_earlier_stamp() {
    let (a, outsider) = (device(1), device(9));

    assert_eq!(
        members(&[join(&outsider, &outsider, 0), join(&a, &a, 5)]),
        ids(&[&a])
    );
    assert!(members(&[join(&outsider, &outsider, 0)]).is_empty());
}

#[test]
fn events_with_bad_signatures_or_certificates_or_outside_authors_count_for_nothing() {
    let (a, b, c, outsider) = (device(1), device(2), device(3), device(9));
    let mut forged = join(&a, &b, 2);
    forged.signature[0] ^= 1;
    let mut wrong_cert = join(&a, &c, 3);
    if let MemberKind::Join { dx_cert, .. } = &mut wrong_cert.kind {
        dx_cert[0] ^= 1;
    }
    let wrong_cert = sign_event(&a, &GROUP, wrong_cert.kind, at(3));

    assert_eq!(
        members(&[
            join(&a, &a, 1),
            forged,
            wrong_cert.clone(),
            join(&outsider, &c, 2)
        ]),
        ids(&[&a])
    );
    assert!(!verify_event(&GROUP, &wrong_cert));
    let other_group = sign_event(&a, &[0x43; 16], join(&a, &b, 2).kind, at(2));
    assert!(!verify_event(&GROUP, &other_group));
}

#[test]
fn a_backdated_removal_does_not_save_its_author_and_mutual_removal_removes_both() {
    let (a, b, c) = (device(1), device(2), device(3));
    // B is stolen. A removes it at 10; the thief signs removals of A and C stamped just after B's join.
    let known = [join(&a, &a, 1), join(&a, &b, 2), join(&a, &c, 3)];
    let removals = [
        remove(&known, &a, &b, 10),
        remove(&known, &b, &a, 2),
        remove(&known, &b, &c, 2),
    ];
    let events = [known.as_slice(), removals.as_slice()].concat();

    let result = table(&events);

    assert!(result.is_removed(b.device_id()) && !result.is_member(b.device_id()));
    assert!(
        result.is_removed(a.device_id()),
        "mutual removal removes both"
    );
    assert_eq!(
        result
            .removed_by(b.device_id())
            .into_iter()
            .collect::<Vec<_>>(),
        vec![a.device_id()]
    );
    assert_eq!(
        result
            .removed_by(a.device_id())
            .into_iter()
            .collect::<Vec<_>>(),
        vec![b.device_id()]
    );
    assert!(result.removed_by(device(7).device_id()).is_empty());
}

#[test]
fn a_removal_counts_whatever_its_stamp() {
    let (a, b, c) = (device(1), device(2), device(3));

    let known = [join(&a, &a, 1), join(&a, &b, 2), join(&a, &c, 50)];
    let removal_of_c = remove(&known, &a, &c, 3);
    let early = table(&[known.as_slice(), std::slice::from_ref(&removal_of_c)].concat());

    assert!(early.is_removed(c.device_id()));
    assert_eq!(
        early.members.keys().copied().collect::<Vec<_>>(),
        ids(&[&a, &b])
    );
}

#[test]
fn events_stamped_before_their_authors_join_count_for_nothing() {
    let (a, b, d) = (device(1), device(2), device(4));
    // B was added at 5; it signs a join, a removal and a name stamped before that.
    let events = [
        join(&a, &a, 1),
        join(&a, &b, 5),
        join(&b, &d, 3),
        remove(&[join(&a, &a, 1)], &b, &a, 4),
        rename(&b, &b, "Backdated", 4),
    ];

    let result = table(&events);

    assert_eq!(
        result.members.keys().copied().collect::<Vec<_>>(),
        ids(&[&a, &b])
    );
    assert!(!result.is_removed(a.device_id()));
    assert_eq!(result.members[&b.device_id()].name, None);
}

#[test]
fn devices_added_by_a_later_removed_device_wait_for_a_confirmation() {
    let (a, b, c) = (device(1), device(2), device(3));
    let (phone, tablet) = (device(4), device(5));
    let mut events = vec![
        join(&a, &a, 1),
        join(&a, &b, 2),
        join(&a, &c, 2),
        join(&b, &phone, 3),
        join(&phone, &tablet, 4),
        remove(&[join(&a, &b, 2)], &a, &b, 6),
        // A quarantined device cannot vouch for another.
        confirm(&phone, &tablet, 7),
    ];

    let before = table(&events);
    events.push(confirm(&c, &phone, 8));
    let after = table(&events);

    assert_eq!(
        before.quarantined.keys().copied().collect::<Vec<_>>(),
        ids(&[&phone, &tablet])
    );
    assert_eq!(
        before.quarantined[&phone.device_id()].added_by,
        b.device_id()
    );
    assert!(!before.is_member(phone.device_id()) && before.is_quarantined(phone.device_id()));
    assert!(after.is_member(phone.device_id()));
    assert_eq!(
        after.members[&phone.device_id()].vouched_by,
        Some(c.device_id())
    );
    assert_eq!(after.members[&phone.device_id()].added_by, b.device_id());
    assert!(
        after.is_member(tablet.device_id()),
        "the phone's join of the tablet counts once the phone is a member"
    );
    assert!(after.quarantined.is_empty());
}

#[test]
fn a_removed_device_never_comes_back() {
    let (a, b) = (device(1), device(2));

    let result = table(&[
        join(&a, &a, 1),
        join(&a, &b, 2),
        remove(&[join(&a, &b, 2)], &a, &b, 3),
        join(&a, &b, 4),
        confirm(&a, &b, 5),
    ]);

    assert!(result.is_removed(b.device_id()));
    assert!(!result.is_member(b.device_id()) && !result.is_quarantined(b.device_id()));
}

#[test]
fn a_device_renames_only_itself_and_the_latest_name_wins() {
    let (a, b) = (device(1), device(2));
    let events = [
        join(&a, &a, 1),
        join(&a, &b, 2),
        rename(&b, &b, "Demo-Phone", 4),
        rename(&b, &b, "Old phone", 3),
        rename(&a, &b, "Hijacked", 9),
    ];

    let result = table(&events);

    assert_eq!(
        result.members[&b.device_id()].name.as_deref(),
        Some("Demo-Phone")
    );
    assert_eq!(result.members[&a.device_id()].name, None);
}

#[test]
fn kinds_from_newer_versions_are_kept_but_ignored() {
    let a = device(1);
    let body = ciborium::Value::Map(vec![(
        ciborium::Value::Integer(0.into()),
        ciborium::Value::Integer(50.into()),
    )]);
    let other = sign_event(&a, &GROUP, MemberKind::Other { kind: 50, body }, at(3));

    assert!(verify_event(&GROUP, &other));
    assert_eq!(members(&[join(&a, &a, 1), other.clone()]), ids(&[&a]));
    let merged = merge_events(
        &GROUP,
        &[join(&a, &a, 1)],
        std::slice::from_ref(&other),
        NOW,
    );
    assert!(merged.contains(&other));
}

#[test]
fn merging_events_is_a_set_union_without_invalid_or_future_events() {
    let (a, b, c) = (device(1), device(2), device(3));
    let ours = vec![join(&a, &a, 1), join(&a, &b, 2)];
    let mut forged = join(&a, &c, 3);
    forged.signature[5] ^= 1;
    let theirs = vec![join(&a, &b, 2), join(&b, &c, 4)];
    let mut with_bad = theirs.clone();
    with_bad.push(forged);
    with_bad.push(remove(&ours, &b, &a, NOW + MAX_CLOCK_AHEAD_MS + 1));

    let merged = merge_events(&GROUP, &ours, &with_bad, NOW);

    assert_eq!(merged.len(), 3);
    assert_eq!(merged, merge_events(&GROUP, &theirs, &ours, NOW));
    assert_eq!(merged, merge_events(&GROUP, &merged, &merged, NOW));
    assert_eq!(merged, merge_events(&GROUP, &[], &merged, NOW));
    let just_in_time = remove(&theirs, &b, &c, NOW + MAX_CLOCK_AHEAD_MS);
    assert_eq!(
        merge_events(&GROUP, &merged, std::slice::from_ref(&just_in_time), NOW).len(),
        4
    );
}

#[test]
fn a_group_is_full_at_sixteen_devices_quarantined_ones_included() {
    let founder = device(1);
    let mut events = vec![join(&founder, &founder, 1)];
    for n in 2..=u8::try_from(MAX_GROUP_MEMBERS).unwrap() {
        events.push(join(&founder, &device(n), u64::from(n)));
        assert_eq!(
            table(&events).is_full(),
            usize::from(n) == MAX_GROUP_MEMBERS,
            "{n}"
        );
    }
    let second = device(2);
    let mut quarantined = events[..2].to_vec();
    for n in 3..=u8::try_from(MAX_GROUP_MEMBERS).unwrap() {
        quarantined.push(join(&second, &device(n), 20 + u64::from(n)));
    }
    let removal_of_second = remove(&quarantined, &founder, &second, 100);
    quarantined.push(removal_of_second);
    quarantined.push(join(&founder, &device(17), 101));

    let result = table(&quarantined);
    assert_eq!(
        result.members.len() + result.quarantined.len(),
        MAX_GROUP_MEMBERS
    );
    assert!(result.is_full());
}

#[test]
fn a_new_member_names_itself_once_its_join_is_stamped() {
    let (a, b) = (device(1), device(2));
    // B signs its name after it received its join, stamped no earlier than the join.
    let events = vec![
        join(&a, &a, 1),
        join(&a, &b, 9),
        rename(&b, &b, "Demo-Phone", 9),
    ];

    let result = table(&events);

    assert_eq!(
        result.members[&b.device_id()].name.as_deref(),
        Some("Demo-Phone")
    );
}

#[test]
fn a_removed_device_cannot_remove_a_device_that_joined_after_its_removal() {
    let (a, b, stolen) = (device(1), device(2), device(3));
    let before = [join(&a, &a, 1), join(&a, &stolen, 2)];
    let cut_off = remove(&before, &a, &stolen, 3);
    let later = join(&a, &b, 4);
    // The thief removes B, naming the only joins it knows, its own join, and a guess.
    let attempts = [
        remove(&before, &stolen, &b, 5),
        removal(&stolen, &b, event_hash(&before[1]), 5),
        removal(&stolen, &b, [7; 32], 5),
    ];
    let mut events = vec![before[0].clone(), before[1].clone(), cut_off, later];
    events.extend(attempts);
    let mut reversed = events.clone();
    reversed.reverse();

    for order in [events, reversed] {
        let result = table(&order);
        assert!(result.is_member(b.device_id()), "B stays");
        assert!(result.is_removed(stolen.device_id()));
        assert!(!result.is_removed(b.device_id()));
    }
}

#[test]
fn a_removal_naming_a_forged_or_foreign_join_has_no_effect() {
    let (a, b, c) = (device(1), device(2), device(3));
    let known = [join(&a, &a, 1), join(&a, &b, 2), join(&a, &c, 3)];
    let mut forged = known[1].clone();
    forged.signature[0] ^= 1;
    let attempts = [
        removal(&a, &b, event_hash(&forged), 4),
        removal(&a, &b, event_hash(&known[2]), 4),
    ];
    let events = [known.as_slice(), attempts.as_slice()].concat();

    let result = table(&events);

    assert!(result.is_member(b.device_id()));
    assert!(result.removed.is_empty());
    let valid = remove(&known, &a, &b, 4);
    let counted = table(&[known.as_slice(), std::slice::from_ref(&valid)].concat());
    assert!(counted.is_removed(b.device_id()));
    assert_eq!(
        counted.members[&a.device_id()].join,
        event_hash(&known[0]),
        "each member names the join a removal must cite"
    );
}

fn other(author: &Identity, size: usize, wall_ms: u64) -> MemberEvent {
    let body = ciborium::Value::Map(vec![
        (
            ciborium::Value::Integer(0.into()),
            ciborium::Value::Integer(50.into()),
        ),
        (
            ciborium::Value::Integer(1.into()),
            ciborium::Value::Bytes(vec![7; size]),
        ),
    ]);
    sign_event(
        author,
        &GROUP,
        MemberKind::Other { kind: 50, body },
        at(wall_ms),
    )
}

fn by(events: &[MemberEvent], author: &Identity) -> usize {
    events
        .iter()
        .filter(|e| e.author == author.device_id())
        .count()
}

#[test]
fn events_of_devices_that_were_never_admitted_are_dropped_when_merged() {
    let (a, b, c, outsider, friend) = (device(1), device(2), device(3), device(9), device(10));
    let ours = vec![join(&a, &a, 1), join(&a, &b, 2)];
    let junk = [
        join(&outsider, &friend, 3),
        join(&friend, &c, 4),
        confirm(&outsider, &b, 5),
        rename(&outsider, &outsider, "Junk", 6),
        other(&outsider, 8, 7),
        removal(&outsider, &b, event_hash(&ours[1]), 8),
        // B signs a join stamped before its own admission.
        join(&b, &c, 1),
    ];
    // A chain: B is admitted by A, C by B, and C names itself; all in one batch.
    let chain = [join(&b, &c, 10), rename(&c, &c, "Demo-Tablet", 11)];

    let merged = merge_events(&GROUP, &ours, &junk, NOW);
    let with_chain = merge_events(&GROUP, &ours, &[junk.as_slice(), &chain].concat(), NOW);

    assert_eq!(merged, ours);
    assert_eq!(with_chain, [ours.as_slice(), &chain].concat());
    assert_eq!(
        table(&with_chain).members[&c.device_id()].name.as_deref(),
        Some("Demo-Tablet")
    );
}

#[test]
fn each_author_signs_a_bounded_number_of_events_and_only_its_latest_name_is_kept() {
    let (a, b) = (device(1), device(2));
    let ours = vec![join(&a, &a, 1), join(&a, &b, 2)];
    let mut flood: Vec<MemberEvent> = (0..40).map(|n| other(&b, 8, 10 + n)).collect();
    flood.push(other(&b, MAX_OTHER_BYTES, 9));
    flood.extend((0..300).map(|n| confirm(&b, &a, 100 + n)));
    flood.extend((0..50).map(|n| rename(&b, &b, &format!("Name {n}"), 1000 + n)));

    let merged = merge_events(&GROUP, &ours, &flood, NOW);

    let others = merged
        .iter()
        .filter(|e| matches!(e.kind, MemberKind::Other { .. }))
        .count();
    let renames = merged
        .iter()
        .filter(|e| matches!(e.kind, MemberKind::Rename { .. }))
        .count();
    assert_eq!(others, MAX_OTHER_PER_AUTHOR, "the oversized one is dropped");
    assert_eq!(renames, 1);
    assert_eq!(by(&merged, &b), MAX_EVENTS_PER_AUTHOR + 1);
    assert_eq!(
        table(&merged).members[&b.device_id()].name.as_deref(),
        Some("Name 49")
    );
    assert_eq!(by(&merged, &a), 2, "other authors are not limited by B");
}

#[test]
fn names_that_break_the_rules_are_ignored() {
    let (a, b) = (device(1), device(2));
    let ours = vec![
        join(&a, &a, 1),
        join(&a, &b, 2),
        rename(&b, &b, "Demo-Phone", 3),
    ];
    let bad = [
        rename(&b, &b, "\u{202E}caM-omeD", 4),
        rename(&b, &b, &"x".repeat(100_000), 5),
        rename(&b, &b, "Demo\nMac", 6),
    ];

    let merged = merge_events(&GROUP, &ours, &bad, NOW);
    let stored = table(&[ours.as_slice(), &bad].concat());

    assert_eq!(merged, ours);
    assert_eq!(
        stored.members[&b.device_id()].name.as_deref(),
        Some("Demo-Phone"),
        "a stored invalid name is ignored too"
    );
}

#[test]
fn only_one_removal_per_author_and_target_naming_a_join_that_counts_is_kept() {
    let (a, b, c) = (device(1), device(2), device(3));
    let ours = vec![join(&a, &a, 1), join(&a, &b, 2), join(&a, &c, 3)];
    let removals: Vec<MemberEvent> = (0..20)
        .map(|n| removal(&b, &c, event_hash(&ours[2]), 10 + n))
        .chain((0u8..20).map(|n| removal(&b, &c, [n; 32], 40 + u64::from(n))))
        .collect();

    let merged = merge_events(&GROUP, &ours, &removals, NOW);

    assert_eq!(merged.len(), ours.len() + 1);
    assert!(table(&merged).is_removed(c.device_id()));
}

/// One scripted event: kind (join, remove, confirm, rename), author, target and stamp.
type Step = (u8, u8, u8, u64);

fn scripted(steps: &[Step]) -> Vec<MemberEvent> {
    let founder = device(1);
    let mut events = vec![join(&founder, &founder, 1)];
    for (kind, author, target, stamp) in steps {
        let (author, target) = (device(*author), device(*target));
        events.push(match kind {
            0 => join(&author, &target, *stamp),
            // The author has seen the events so far.
            1 => remove(&events, &author, &target, *stamp),
            2 => confirm(&author, &target, *stamp),
            _ => rename(&author, &target, "Demo-PC", *stamp),
        });
    }
    events
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    proptest::collection::vec((0u8..4, 1u8..=5, 1u8..=5, 0u64..40), 0..14)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn the_member_table_does_not_depend_on_the_order_events_arrive_in(
        (events, shuffled) in steps().prop_map(|s| scripted(&s)).prop_flat_map(|events| {
            let shuffled = Just(events.clone()).prop_shuffle();
            (Just(events), shuffled)
        }),
        split in 0usize..16,
    ) {
        let cut = split.min(shuffled.len());
        let (first, second) = shuffled.split_at(cut);
        let one_way = merge_events(&GROUP, first, second, NOW);
        let other_way = merge_events(&GROUP, second, first, NOW);

        prop_assert_eq!(&one_way, &other_way);
        prop_assert_eq!(table(&events), table(&shuffled));
        prop_assert_eq!(table(&events), table(&one_way));
    }

    #[test]
    fn removed_devices_are_never_members_and_every_member_is_vouched_for_by_a_member(
        events in steps().prop_map(|s| scripted(&s)),
    ) {
        let result = table(&events);

        for device in result.removed.keys() {
            prop_assert!(!result.members.contains_key(device));
            prop_assert!(!result.quarantined.contains_key(device));
        }
        for (device, member) in &result.members {
            prop_assert!(!result.quarantined.contains_key(device));
            match member.vouched_by {
                Some(voucher) => {
                    prop_assert!(result.members.contains_key(&voucher));
                }
                None => {
                    prop_assert_eq!(*device, result.founder);
                }
            }
        }
    }
}
