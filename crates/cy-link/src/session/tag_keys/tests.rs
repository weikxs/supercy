use zeroize::Zeroizing;

use super::{MAX_EPOCHS, ROTATE_AFTER_MS, TRANSITION_MS, TagKeyRing};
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
