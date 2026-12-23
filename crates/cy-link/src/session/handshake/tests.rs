use std::sync::Mutex;
use std::time::Duration;

use tokio::io::{AsyncReadExt, duplex};
use tokio::time::Instant;

use super::{
    MSG1_LEN, MSG2_LEN, REPLAY_CAPACITY, ReplayCache, decoy_reply, initiate, linger, linger_for,
    refusal_linger, respond,
};
use crate::session::slot::Slot;
use crate::session::testing::{
    answer, first_message, founded, members_except, params, two_members,
};

#[tokio::test]
async fn two_members_complete_the_handshake_and_share_transport_keys() {
    let (group, founder, member) = two_members();
    let (mut left, mut right) = duplex(4096);
    let cache = Mutex::new(ReplayCache::default());
    let bound = params(1, 7);
    let members = members_except(&group, founder.device_id());

    let founder_dx = founder.dx_public();
    let (initiated, responded) = tokio::join!(
        initiate(
            &mut left,
            member.exchange_secret(),
            founder.device_id(),
            &founder_dx,
            &bound
        ),
        respond(
            &mut right,
            founder.exchange_secret(),
            &members,
            &bound,
            &cache
        ),
    );

    let (initiated, responded) = (initiated.unwrap(), responded.unwrap());
    assert_eq!(initiated.peer, founder.device_id());
    assert_eq!(responded.peer, member.device_id());
    assert_eq!(initiated.handshake_hash, responded.handshake_hash);
    let mut sealed = [0u8; 64];
    let len = initiated
        .transport
        .write_message(0, b"Hello from Supercy", &mut sealed)
        .unwrap();
    let mut opened = [0u8; 64];
    let read = responded
        .transport
        .read_message(0, &sealed[..len], &mut opened)
        .unwrap();
    assert_eq!(&opened[..read], b"Hello from Supercy");
    assert!(format!("{initiated:?}").starts_with("Established"));
}

#[tokio::test]
async fn a_stranger_is_refused_with_a_reply_of_the_same_size() {
    let (group, founder, _) = two_members();
    let (_, stranger) = founded();
    let bound = params(1, 7);
    let cache = Mutex::new(ReplayCache::default());
    let first = first_message(&stranger, founder.device_id(), &founder.dx_public(), &bound).await;

    let (accepted, reply) = answer(
        &first,
        &founder,
        &members_except(&group, founder.device_id()),
        &bound,
        &cache,
    )
    .await;

    assert_eq!(first.len(), MSG1_LEN);
    assert!(!accepted);
    assert_eq!(reply.len(), MSG2_LEN);
}

#[tokio::test]
async fn the_initiator_cannot_tell_a_refusal_from_an_unreadable_reply() {
    let (group, founder, _) = two_members();
    let (_, stranger) = founded();
    let (mut left, mut right) = duplex(4096);
    let cache = Mutex::new(ReplayCache::default());
    let bound = params(1, 7);
    let members = members_except(&group, founder.device_id());

    let founder_dx = founder.dx_public();
    let (initiated, responded) = tokio::join!(
        initiate(
            &mut left,
            stranger.exchange_secret(),
            founder.device_id(),
            &founder_dx,
            &bound
        ),
        respond(
            &mut right,
            founder.exchange_secret(),
            &members,
            &bound,
            &cache
        ),
    );

    assert!(matches!(initiated, Err(super::HandshakeError::Refused)));
    assert!(matches!(responded, Err(super::HandshakeError::Refused)));
}

#[tokio::test]
async fn a_first_message_replayed_in_the_same_slot_gets_no_reply() {
    let (group, founder, member) = two_members();
    let bound = params(1, 7);
    let cache = Mutex::new(ReplayCache::default());
    let members = members_except(&group, founder.device_id());
    let first = first_message(&member, founder.device_id(), &founder.dx_public(), &bound).await;

    let (accepted, _) = answer(&first, &founder, &members, &bound, &cache).await;
    let (replayed, reply) = answer(&first, &founder, &members, &bound, &cache).await;

    assert!(accepted);
    assert!(!replayed);
    assert_eq!(reply.len(), MSG2_LEN);
}

#[tokio::test]
async fn a_first_message_from_another_slot_or_registration_gets_no_reply() {
    let (group, founder, member) = two_members();
    let members = members_except(&group, founder.device_id());
    let recorded = params(1, 7);
    let first = first_message(
        &member,
        founder.device_id(),
        &founder.dx_public(),
        &recorded,
    )
    .await;

    for later in [params(2, 7), params(1, 8)] {
        let cache = Mutex::new(ReplayCache::default());
        let (accepted, reply) = answer(&first, &founder, &members, &later, &cache).await;

        assert!(!accepted);
        assert_eq!(reply.len(), MSG2_LEN);
    }
}

#[tokio::test]
async fn a_removed_member_is_refused() {
    let (group, founder, member) = two_members();
    let removed = group
        .remove(
            &founder,
            member.device_id(),
            crate::session::testing::NOW_MS,
        )
        .unwrap();
    let bound = params(1, 7);
    let cache = Mutex::new(ReplayCache::default());
    let first = first_message(&member, founder.device_id(), &founder.dx_public(), &bound).await;

    let (accepted, _) = answer(
        &first,
        &founder,
        &members_except(&removed, founder.device_id()),
        &bound,
        &cache,
    )
    .await;

    assert!(!accepted);
}

#[tokio::test]
async fn malformed_first_messages_are_refused() {
    let (group, founder, _) = two_members();
    let bound = params(1, 7);
    let cache = Mutex::new(ReplayCache::default());
    let members = members_except(&group, founder.device_id());

    for first in [
        vec![],
        vec![1u8; MSG1_LEN - 1],
        vec![1u8; MSG1_LEN + 1],
        vec![0u8; MSG1_LEN],
    ] {
        let (accepted, reply) = answer(&first, &founder, &members, &bound, &cache).await;

        assert!(!accepted);
        assert_eq!(reply.len(), MSG2_LEN);
    }
}

#[test]
fn the_replay_cache_is_bounded_per_slot_and_forgets_old_slots() {
    let mut cache = ReplayCache::default();
    let key = |n: usize| {
        let mut key = [0u8; 32];
        key[..8].copy_from_slice(&u64::try_from(n).unwrap().to_be_bytes());
        key
    };

    for n in 0..REPLAY_CAPACITY {
        assert!(cache.record(Slot(5), key(n)));
    }

    assert!(!cache.record(Slot(5), key(0)), "seen before");
    assert!(!cache.record(Slot(5), key(REPLAY_CAPACITY)), "full");
    assert!(cache.record(Slot(6), key(0)), "another slot");
    assert!(cache.record(Slot(8), key(0)), "slots 5 and 6 are forgotten");
    assert!(cache.record(Slot(7), key(1)));
    assert!(cache.record(Slot(5), key(0)), "slot 5 was forgotten");
}

#[test]
fn decoy_replies_are_fresh_each_time() {
    let (first, second) = (decoy_reply(), decoy_reply());

    assert_ne!(first, second);
    assert_eq!(first.len(), MSG2_LEN);
    assert_eq!(
        first[31] & 0x80,
        0,
        "an X25519 public key, as a real reply carries"
    );
}

#[tokio::test]
async fn a_refused_connection_stays_open_until_its_linger_ends() {
    let (group, founder, _) = two_members();
    let (_, stranger) = founded();
    let (mut left, mut right) = duplex(4096);
    let cache = Mutex::new(ReplayCache::default());
    let bound = params(1, 7);
    let members = members_except(&group, founder.device_id());
    let founder_dx = founder.dx_public();
    let (initiated, responded) = tokio::join!(
        initiate(
            &mut left,
            stranger.exchange_secret(),
            founder.device_id(),
            &founder_dx,
            &bound
        ),
        respond(
            &mut right,
            founder.exchange_secret(),
            &members,
            &bound,
            &cache
        ),
    );
    assert!(initiated.is_err() && responded.is_err());

    let limit = Duration::from_millis(200);
    let started = Instant::now();
    let mut rest = Vec::new();
    let ((), read) = tokio::join!(linger(&mut right, limit), left.read_to_end(&mut rest));

    assert!(read.is_ok());
    assert!(started.elapsed() >= limit, "not closed at once");
}

#[test]
fn a_refusal_lingers_between_half_the_start_time_and_all_of_it() {
    let start = Duration::from_secs(10);

    assert_eq!(linger_for(start, 0), Duration::from_secs(5));
    assert_eq!(linger_for(start, u16::MAX), start);
    assert!(linger_for(start, u16::MAX / 2) > Duration::from_secs(7));
    for _ in 0..32 {
        let wait = refusal_linger(start);
        assert!(wait >= Duration::from_secs(5) && wait <= start, "{wait:?}");
    }
}
