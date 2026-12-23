use std::collections::BTreeSet;
use std::net::IpAddr;

use super::{
    GENERAL_SLOTS, HANDSHAKE_BURST, HANDSHAKE_REFILL_MS, HandshakeGate, MAX_ADDRESSES, PeerBook,
    Permit, RESERVED_BURST, RESERVED_SLOTS, SUSPECT_MS, SessionRank, initiates,
};
use crate::identity::DeviceId;
use crate::session::slot::Slot;
use crate::session::testing::params;

const LOW: DeviceId = DeviceId([1; 32]);
const HIGH: DeviceId = DeviceId([2; 32]);

fn ip(last: u8) -> IpAddr {
    IpAddr::from([192, 168, 0, last])
}

#[test]
fn handshakes_from_anywhere_share_a_few_slots_and_a_global_rate() {
    let mut gate = HandshakeGate::new(0);

    let first: Vec<Option<Permit>> = (0..=GENERAL_SLOTS).map(|_| gate.begin(false, 0)).collect();

    assert!(first[..4].iter().all(|p| *p == Some(Permit::General)));
    assert_eq!(first[4], None, "every general slot is taken");
    for _ in 0..GENERAL_SLOTS {
        gate.end(Permit::General);
    }
    for _ in GENERAL_SLOTS..HANDSHAKE_BURST {
        assert_eq!(gate.begin(false, 0), Some(Permit::General));
        gate.end(Permit::General);
    }
    assert_eq!(gate.begin(false, 0), None, "the burst is spent");
    assert_eq!(
        gate.begin(false, HANDSHAKE_REFILL_MS),
        Some(Permit::General),
        "the rate refills"
    );
    assert_eq!(gate.begin(false, HANDSHAKE_REFILL_MS), None);
}

#[test]
fn addresses_where_members_were_seen_have_reserved_slots() {
    let mut gate = HandshakeGate::new(0);
    for _ in 0..GENERAL_SLOTS {
        gate.begin(false, 0).unwrap();
    }

    let known: Vec<Option<Permit>> = (0..RESERVED_SLOTS).map(|_| gate.begin(true, 0)).collect();

    assert!(known.iter().all(|p| *p == Some(Permit::Reserved)));
    assert_eq!(
        gate.begin(true, 0),
        None,
        "reserved and general slots are full"
    );
    gate.end(Permit::Reserved);
    assert_eq!(gate.begin(true, 0), Some(Permit::Reserved));
}

#[test]
fn the_lower_key_initiates_and_the_higher_one_after_the_fallback() {
    assert!(initiates(LOW, HIGH, 1_000, 1_000, 30_000));
    assert!(!initiates(HIGH, LOW, 1_000, 30_999, 30_000));
    assert!(initiates(HIGH, LOW, 1_000, 31_000, 30_000));
}

#[test]
fn both_devices_keep_the_same_of_two_sessions() {
    let by_low = SessionRank {
        initiator: LOW,
        handshake_hash: [9; 32],
    };
    let by_high = SessionRank {
        initiator: HIGH,
        handshake_hash: [1; 32],
    };
    let by_low_again = SessionRank {
        initiator: LOW,
        handshake_hash: [3; 32],
    };

    assert!(
        by_low < by_high,
        "the session the lower key initiated stays"
    );
    assert!(by_low_again < by_low, "then the smaller handshake hash");
}

#[test]
fn an_address_showing_two_members_in_one_slot_is_ignored_for_a_while() {
    let mut book = PeerBook::default();

    assert!(book.admit_address(ip(9), LOW, [1; 8], Slot(3), 0));
    assert!(book.admit_address(ip(9), LOW, [1; 8], Slot(3), 10));
    assert!(
        book.admit_address(ip(9), LOW, [2; 8], Slot(4), 20),
        "a new slot, a new hint"
    );
    assert!(
        !book.admit_address(ip(9), HIGH, [3; 8], Slot(4), 30),
        "two members in slot 4"
    );
    assert!(!book.admit_address(ip(9), LOW, [2; 8], Slot(4), 40));
    assert!(!book.admit_address(ip(9), LOW, [2; 8], Slot(5), SUSPECT_MS));
    assert!(book.admit_address(ip(9), LOW, [2; 8], Slot(5), SUSPECT_MS + 30));
    assert!(book.admit_address(ip(10), HIGH, [3; 8], Slot(4), 50));
    assert!(book.admit_address(ip(11), LOW, [7; 8], Slot(1), 0));
    assert!(
        book.admit_address(ip(11), LOW, [7; 8], Slot(2), 10),
        "the same hint seen again in the next slot"
    );
    assert!(
        book.admit_address(ip(11), LOW, [8; 8], Slot(2), 20),
        "a registration renewed at the start of slot 2"
    );
    assert!(
        book.admit_address(ip(11), LOW, [9; 8], Slot(2), 30),
        "the same member registered again after a network change"
    );
}

#[test]
fn the_remembered_addresses_stay_bounded_when_all_are_current() {
    let mut book = PeerBook::default();
    let count = u32::try_from(MAX_ADDRESSES).unwrap() + 40;

    for n in 0..count {
        let addr = IpAddr::from((0x0a00_0000 + n).to_be_bytes());
        assert!(book.admit_address(addr, LOW, [1; 8], Slot(7), 0));
    }

    assert_eq!(book.addresses.len(), MAX_ADDRESSES);
}

#[test]
fn suspect_addresses_are_the_last_to_be_forgotten() {
    let mut book = PeerBook::default();
    assert!(book.admit_address(ip(1), LOW, [1; 8], Slot(7), 0));
    assert!(!book.admit_address(ip(1), HIGH, [2; 8], Slot(7), 0));

    for n in 0..u32::try_from(MAX_ADDRESSES).unwrap() {
        let addr = IpAddr::from((0x0a00_0000 + n).to_be_bytes());
        book.admit_address(addr, LOW, [1; 8], Slot(7), 0);
    }

    assert!(
        !book.admit_address(ip(1), LOW, [1; 8], Slot(7), 10),
        "still suspect"
    );
}

#[test]
fn a_flood_from_a_members_address_has_a_rate_of_its_own() {
    let mut gate = HandshakeGate::new(0);

    for _ in 0..RESERVED_BURST {
        assert_eq!(gate.begin(true, 0), Some(Permit::Reserved));
        gate.end(Permit::Reserved);
    }

    assert_eq!(
        gate.begin(true, 0),
        Some(Permit::General),
        "the reserved burst is spent; the general pool is next"
    );
    gate.end(Permit::General);
    assert_eq!(
        gate.begin(true, HANDSHAKE_REFILL_MS),
        Some(Permit::Reserved),
        "the reserved rate refills"
    );
}

#[test]
fn found_members_are_tried_in_turn_with_growing_waits() {
    let mut book = PeerBook::default();
    let members: BTreeSet<DeviceId> = [LOW, HIGH].into();
    let none = BTreeSet::new();
    book.found(HIGH, vec![(ip(9), None)], 4_000, params(0, 1), 0);

    let due = book.due(LOW, &members, &none, 0, 30_000);
    assert_eq!(due.len(), 1);
    assert!(
        book.due(LOW, &members, &none, 0, 30_000).is_empty(),
        "already connecting"
    );
    book.failed(HIGH, 0, 100, 1_000);
    assert!(book.due(LOW, &members, &none, 99, 30_000).is_empty());
    assert_eq!(book.due(LOW, &members, &none, 100, 30_000).len(), 1);
    book.failed(HIGH, 100, 100, 1_000);
    assert!(
        book.due(LOW, &members, &none, 299, 30_000).is_empty(),
        "twice as long"
    );
    assert_eq!(book.due(LOW, &members, &none, 300, 30_000).len(), 1);
    book.connected(HIGH);
    assert_eq!(book.candidate(HIGH).unwrap().failures, 0);
    let connected: BTreeSet<DeviceId> = [HIGH].into();
    assert!(book.due(LOW, &members, &connected, 400, 30_000).is_empty());
    book.ended(HIGH, 500);
    assert_eq!(book.due(LOW, &members, &none, 500, 30_000).len(), 1);
}

#[test]
fn the_higher_key_waits_for_the_fallback_and_stale_or_removed_peers_are_forgotten() {
    let mut book = PeerBook::default();
    let members: BTreeSet<DeviceId> = [LOW, HIGH].into();
    let none = BTreeSet::new();
    book.found(LOW, vec![(ip(9), None)], 4_000, params(0, 1), 1_000);
    book.found(LOW, vec![(ip(8), None)], 4_001, params(0, 2), 2_000);

    assert!(book.due(HIGH, &members, &none, 30_999, 30_000).is_empty());
    let due = book.due(HIGH, &members, &none, 31_000, 30_000);
    assert_eq!(due[0].port, 4_001, "the newest announcement");
    book.failed(LOW, 31_000, 100, 1_000);
    book.forget_stale(Slot(2));
    assert!(book.candidate(LOW).is_none());

    book.found(LOW, vec![(ip(9), None)], 4_000, params(5, 1), 0);
    book.member_seen_at(LOW, ip(9));
    assert!(book.is_member_address(ip(9)));
    assert!(!book.is_member_address(ip(10)));
    book.keep_members(&[HIGH].into());
    assert!(book.candidate(LOW).is_none());
    assert!(!book.is_member_address(ip(9)));
    assert!(book.due(HIGH, &members, &none, 0, 0).is_empty());
}
