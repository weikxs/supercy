use zeroize::Zeroizing;

use super::{MAX_EPOCHS, ROTATE_AFTER_MS, TRANSITION_MS, TagKeyRing};
use crate::group::Group;
use crate::membership::MAX_CLOCK_AHEAD_MS;
use crate::session::SyncError;
use crate::session::advert::{Registration, recognise};
use crate::session::rekey::{RekeyEnvelope, RekeyError, RekeyNotice};
use crate::session::slot::Slot;
use crate::session::testing::{NOW_MS, admitted, two_members};

#[test]
fn a_ring_starts_from_the_group_key_and_rotates_after_a_removal() {
    let (group, founder, member) = two_members();
    let ring = TagKeyRing::from_group(&group, NOW_MS);

    assert_eq!(ring.current_epoch(), 0);
    assert_eq!(ring.current_key(), group.tag_key());
    assert!(
        ring.envelopes(NOW_MS).is_empty(),
        "the pairing key has no notice"
    );
    assert!(!ring.rotation_due(&group, NOW_MS));
    assert!(ring.rotation_due(&group, NOW_MS + ROTATE_AFTER_MS));
    let removed = group.remove(&founder, member.device_id(), NOW_MS).unwrap();
    assert!(ring.rotation_due(&removed, NOW_MS));

    let (rotated, envelope) = ring.rotated(&founder, &removed, NOW_MS).unwrap();

    assert_eq!(rotated.current_epoch(), 1);
    assert_eq!(*envelope.key, *rotated.current_key());
    assert_ne!(rotated.current_key(), group.tag_key());
    assert!(!rotated.rotation_due(&removed, NOW_MS));
    assert_eq!(rotated.envelopes(NOW_MS), vec![envelope]);
    assert_eq!(
        rotated.accepted_keys(NOW_MS).len(),
        2,
        "old and new in transition"
    );
    assert_eq!(
        rotated.accepted_keys(NOW_MS + TRANSITION_MS),
        vec![rotated.current_key()],
        "only the new one after the transition"
    );
    assert!(format!("{rotated:?}").contains("epoch: 1"));
}

#[test]
fn a_removed_device_cannot_recognise_announcements_after_the_rekey() {
    let (group, founder, member) = two_members();
    let (group, removed) = admitted(&group, &founder);
    let ring = TagKeyRing::from_group(&group, NOW_MS);
    let without = group.remove(&founder, removed.device_id(), NOW_MS).unwrap();
    let (rotated, envelope) = ring.rotated(&founder, &without, NOW_MS).unwrap();
    let members_ring = ring
        .accepting(&envelope, &without, NOW_MS)
        .unwrap()
        .unwrap();
    let registration = Registration::new(Slot(0)).unwrap();
    let advert = registration.advert(rotated.current_key(), founder.device_id());

    let by_member = recognise(
        &advert,
        &without.members(),
        member.device_id(),
        &members_ring.accepted_keys(NOW_MS),
        Slot(0),
    );
    let by_removed = recognise(
        &advert,
        &group.members(),
        removed.device_id(),
        &ring.accepted_keys(NOW_MS),
        Slot(0),
    );

    assert_eq!(by_member, Some((founder.device_id(), Slot(0))));
    assert_eq!(by_removed, None);
}

#[test]
fn received_envelopes_are_checked() {
    let (group, founder, member) = two_members();
    let (_, stranger) = crate::session::testing::founded();
    let ring = TagKeyRing::from_group(&group, NOW_MS);
    let (_, envelope) = ring.rotated(&founder, &group, NOW_MS).unwrap();
    let key = Zeroizing::new([4u8; 32]);
    let notice = |author: &crate::identity::Identity, created: u64| {
        RekeyNotice::sign(author, group.group_id(), 1, created, 0, &key)
    };

    assert_eq!(
        ring.accepting(&envelope, &group, NOW_MS)
            .map(|r| r.is_some()),
        Ok(true)
    );
    let forged = RekeyEnvelope {
        notice: RekeyNotice {
            epoch: 7,
            ..envelope.notice.clone()
        },
        key: envelope.key.clone(),
    };
    let wrong_key = RekeyEnvelope {
        notice: envelope.notice.clone(),
        key: Zeroizing::new([5; 32]),
    };
    let from_stranger = RekeyEnvelope {
        notice: notice(&stranger, NOW_MS),
        key: key.clone(),
    };
    let from_the_future = RekeyEnvelope {
        notice: notice(&member, NOW_MS + MAX_CLOCK_AHEAD_MS + 1),
        key: key.clone(),
    };
    let check = |e: &RekeyEnvelope| ring.accepting(e, &group, NOW_MS).map(|_| ());
    assert_eq!(check(&forged), Err(RekeyError::BadSignature));
    assert_eq!(check(&wrong_key), Err(RekeyError::BadCommitment));
    assert_eq!(check(&from_stranger), Err(RekeyError::NotAMember));
    assert_eq!(check(&from_the_future), Err(RekeyError::FromTheFuture));
    let removed = group.remove(&founder, member.device_id(), NOW_MS).unwrap();
    let by_removed = RekeyEnvelope {
        notice: notice(&member, NOW_MS),
        key,
    };
    assert_eq!(
        ring.accepting(&by_removed, &removed, NOW_MS).map(|_| ()),
        Err(RekeyError::NotAMember)
    );
}

#[test]
fn two_members_rotating_at_once_keep_the_same_key() {
    let (group, founder, member) = two_members();
    let ring = TagKeyRing::from_group(&group, NOW_MS);
    let (ours, our_envelope) = ring.rotated(&founder, &group, NOW_MS).unwrap();
    let (theirs, their_envelope) = ring.rotated(&member, &group, NOW_MS).unwrap();

    let ours = ours
        .accepting(&their_envelope, &group, NOW_MS)
        .unwrap()
        .unwrap();
    let theirs = theirs
        .accepting(&our_envelope, &group, NOW_MS)
        .unwrap()
        .unwrap();

    assert_eq!(ours.current_key(), theirs.current_key());
    assert_eq!(ours.current_epoch(), 1);
    assert_eq!(ours.accepted_keys(NOW_MS).len(), 3);
    assert_eq!(
        ours.accepting(&their_envelope, &group, NOW_MS),
        Ok(None),
        "known already"
    );
}

#[test]
fn the_key_received_when_pairing_takes_its_epoch_from_the_signed_notice() {
    let (group, founder, _) = two_members();
    let ring = TagKeyRing::from_group(&group, NOW_MS);
    let (rotated, _) = ring.rotated(&founder, &group, NOW_MS).unwrap();
    let (rotated, envelope) = rotated.rotated(&founder, &group, NOW_MS).unwrap();
    let handed_over = group.with_tag_key(rotated.current_key());
    let newcomer = TagKeyRing::from_group(&handed_over, NOW_MS);

    let newcomer = newcomer
        .accepting(&envelope, &group, NOW_MS)
        .unwrap()
        .unwrap();

    assert_eq!(newcomer.current_epoch(), 2);
    assert_eq!(newcomer.current_key(), rotated.current_key());
    assert_eq!(newcomer.accepted_keys(NOW_MS).len(), 1);
}

#[test]
fn a_ring_survives_storage_and_damaged_bytes_are_refused() {
    let (group, founder, _) = two_members();
    let mut ring = TagKeyRing::from_group(&group, NOW_MS);
    for _ in 0..MAX_EPOCHS + 2 {
        ring = ring.rotated(&founder, &group, NOW_MS).unwrap().0;
    }

    let restored = TagKeyRing::from_bytes(&ring.to_bytes()).unwrap();

    assert_eq!(restored, ring);
    assert_eq!(ring.accepted_keys(NOW_MS).len(), MAX_EPOCHS);
    assert_eq!(TagKeyRing::from_bytes(b"\xff"), Err(SyncError::Damaged));
    assert_eq!(
        TagKeyRing::from_bytes(&vec![0u8; 20_000].into_boxed_slice()),
        Err(SyncError::Damaged)
    );
    let empty = {
        let mut bytes = Vec::new();
        ciborium::ser::into_writer(&ciborium::Value::Array(vec![]), &mut bytes).unwrap();
        bytes
    };
    assert_eq!(TagKeyRing::from_bytes(&empty), Err(SyncError::Damaged));
}

#[test]
fn a_notice_that_skips_epochs_or_claims_unknown_removals_is_refused() {
    let (group, founder, member) = two_members();
    let (group, other) = admitted(&group, &founder);
    let ring = TagKeyRing::from_group(&group, NOW_MS);
    let without = group.remove(&founder, other.device_id(), NOW_MS).unwrap();
    let key = Zeroizing::new([4u8; 32]);
    let envelope = |epoch: u32, removed: u32, created: u64| RekeyEnvelope {
        notice: RekeyNotice::sign(&member, group.group_id(), epoch, created, removed, &key),
        key: key.clone(),
    };
    let check = |e: &RekeyEnvelope, group: &Group, now: u64| {
        ring.accepting(e, group, now).map(|r| r.is_some())
    };
    let later = NOW_MS + 2 * ROTATE_AFTER_MS;

    assert_eq!(
        check(&envelope(u32::MAX, 0, NOW_MS), &group, NOW_MS),
        Err(RekeyError::TooFarAhead),
        "an epoch at the end of the counter"
    );
    assert_eq!(
        check(&envelope(2, 0, NOW_MS), &group, NOW_MS),
        Err(RekeyError::TooFarAhead)
    );
    assert_eq!(
        check(&envelope(1, u32::MAX, NOW_MS), &group, NOW_MS),
        Err(RekeyError::TooFarAhead),
        "more removals than this device knows of"
    );
    assert_eq!(check(&envelope(1, 0, NOW_MS), &group, NOW_MS), Ok(true));
    assert_eq!(
        check(&envelope(2, 1, NOW_MS), &without, NOW_MS),
        Ok(true),
        "a removal this device knows of may have made an epoch it missed"
    );
    assert_eq!(
        check(&envelope(2, 2, NOW_MS), &without, NOW_MS),
        Err(RekeyError::TooFarAhead)
    );
    assert_eq!(
        check(&envelope(3, 0, later), &group, later),
        Ok(true),
        "a device that was away missed two rotations"
    );
    assert_eq!(
        check(&envelope(4, 0, later), &group, later),
        Err(RekeyError::TooFarAhead)
    );
}

#[test]
fn removing_the_device_that_made_the_current_key_rotates_and_drops_its_keys() {
    let (group, founder, member) = two_members();
    let ring = TagKeyRing::from_group(&group, NOW_MS);
    let (_, by_member) = ring.rotated(&member, &group, NOW_MS).unwrap();
    let ring = ring.accepting(&by_member, &group, NOW_MS).unwrap().unwrap();
    assert_eq!(*ring.current_key(), *by_member.key);
    let removed = group.remove(&founder, member.device_id(), NOW_MS).unwrap();
    assert!(ring.rotation_due(&removed, NOW_MS));

    let (rotated, envelope) = ring.rotated(&founder, &removed, NOW_MS).unwrap();

    assert_eq!(rotated.current_epoch(), 2);
    assert!(!rotated.accepted_keys(NOW_MS).contains(&&*by_member.key));
    assert_eq!(rotated.envelopes(NOW_MS), vec![envelope]);
    assert!(!rotated.rotation_due(&removed, NOW_MS));
}

#[test]
fn a_run_of_epochs_is_taken_in_order_whatever_order_it_arrives_in() {
    let (group, founder, member) = two_members();
    let ring = TagKeyRing::from_group(&group, NOW_MS);
    let (first, one) = ring.rotated(&founder, &group, NOW_MS).unwrap();
    let (second, two) = first.rotated(&founder, &group, NOW_MS).unwrap();

    let caught_up = ring
        .accepting_all(&[two.clone(), one.clone()], &group, NOW_MS)
        .unwrap();

    assert_eq!(caught_up.current_epoch(), 2);
    assert_eq!(caught_up.current_key(), second.current_key());
    assert_eq!(
        caught_up.accepting_all(&[one.clone(), two.clone()], &group, NOW_MS),
        None
    );
    // A device that just paired holds the current key without its epoch; a member's notice for that key
    // may not name an epoch at the end of the counter.
    let newcomer = TagKeyRing::from_group(&group.with_tag_key(second.current_key()), NOW_MS);
    let current = Zeroizing::new(*second.current_key());
    let poisoned = RekeyEnvelope {
        notice: RekeyNotice::sign(&member, group.group_id(), u32::MAX, NOW_MS, 0, &current),
        key: current,
    };
    assert_eq!(
        newcomer.accepting(&poisoned, &group, NOW_MS).map(|_| ()),
        Err(RekeyError::TooFarAhead)
    );
    let joined = newcomer
        .accepting_all(&[poisoned, one, two], &group, NOW_MS)
        .unwrap();
    assert_eq!(joined.current_epoch(), 2);
    assert_eq!(joined.accepted_keys(NOW_MS).len(), 2);
}
