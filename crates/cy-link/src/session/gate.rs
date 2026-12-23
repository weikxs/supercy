//! Connection management, as plain state with the time passed in.
//!
//! - [`HandshakeGate`]: incoming handshakes share a global rate ([`HANDSHAKE_BURST`] at once, then one every
//!   [`HANDSHAKE_REFILL_MS`]) and [`GENERAL_SLOTS`] concurrent slots; addresses where members were last seen
//!   have [`RESERVED_SLOTS`] more of their own, under a rate of their own ([`RESERVED_BURST`]), so a flood from
//!   elsewhere cannot keep members out and a flood from a member's address cannot run unbounded.
//! - [`initiates`]: the device with the lower `DS` public key connects; the other one does too once it has
//!   seen the peer for the role fallback time without a session.
//! - [`SessionRank`]: when two sessions with one peer exist, both devices keep the same one.
//! - [`PeerBook`]: the members found, where, the addresses that showed two different members in one slot, and
//!   when to try each peer again. Only recognised announcements reach it, so a stranger cannot mark an address.

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

use super::advert::HINT_LEN;
use super::handshake::HandshakeParams;
use super::slot::Slot;
use crate::identity::DeviceId;

/// Concurrent handshakes from any address.
pub const GENERAL_SLOTS: u32 = 4;
/// Concurrent handshakes reserved for addresses where members were last seen.
pub const RESERVED_SLOTS: u32 = 4;
/// Handshakes allowed at once before the rate applies.
pub const HANDSHAKE_BURST: u32 = 8;
/// One more handshake is allowed every this many milliseconds.
pub const HANDSHAKE_REFILL_MS: u64 = 250;
/// Handshakes from members' addresses allowed at once before their own rate applies; it refills at the same
/// pace as the general one.
pub const RESERVED_BURST: u32 = 8;
/// How long an address that showed two different members in one slot is ignored.
pub const SUSPECT_MS: u64 = 60 * 60 * 1000;
/// The most addresses remembered.
pub const MAX_ADDRESSES: usize = 256;
/// The most addresses of one announcement that are looked at.
pub const MAX_ANNOUNCED_ADDRESSES: usize = 16;

/// Which pool a handshake was let in from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permit {
    /// The general pool, which the rate limits.
    General,
    /// The pool reserved for addresses where members were seen.
    Reserved,
}

/// Admission of incoming handshakes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandshakeGate {
    tokens: u32,
    reserved_tokens: u32,
    refilled_ms: u64,
    general: u32,
    reserved: u32,
}

impl HandshakeGate {
    /// A gate with a full burst at `now_ms`.
    #[must_use]
    pub fn new(now_ms: u64) -> Self {
        Self {
            tokens: HANDSHAKE_BURST,
            reserved_tokens: RESERVED_BURST,
            refilled_ms: now_ms,
            general: 0,
            reserved: 0,
        }
    }

    /// Lets a handshake from an address in, or not. `known` says whether a member was last seen there; such
    /// an address uses the reserved pool while it has a slot and its rate allows, then the general one.
    pub fn begin(&mut self, known: bool, now_ms: u64) -> Option<Permit> {
        self.refill(now_ms);
        if known && self.reserved < RESERVED_SLOTS && self.reserved_tokens > 0 {
            self.reserved_tokens -= 1;
            self.reserved += 1;
            return Some(Permit::Reserved);
        }
        if self.tokens == 0 || self.general >= GENERAL_SLOTS {
            return None;
        }
        self.tokens -= 1;
        self.general += 1;
        Some(Permit::General)
    }

    /// The handshake let in with `permit` ended.
    pub fn end(&mut self, permit: Permit) {
        match permit {
            Permit::General => self.general = self.general.saturating_sub(1),
            Permit::Reserved => self.reserved = self.reserved.saturating_sub(1),
        }
    }

    fn refill(&mut self, now_ms: u64) {
        let elapsed = now_ms.saturating_sub(self.refilled_ms);
        let earned = elapsed / HANDSHAKE_REFILL_MS;
        if earned == 0 {
            return;
        }
        let earned = u32::try_from(earned).unwrap_or(u32::MAX);
        self.tokens = self.tokens.saturating_add(earned).min(HANDSHAKE_BURST);
        self.reserved_tokens = self
            .reserved_tokens
            .saturating_add(earned)
            .min(RESERVED_BURST);
        self.refilled_ms = now_ms;
    }
}

/// Whether `me` connects to `peer` now: always when its key is lower, else once `peer` has been seen for
/// `fallback_ms` without a session.
#[must_use]
pub fn initiates(
    me: DeviceId,
    peer: DeviceId,
    seen_ms: u64,
    now_ms: u64,
    fallback_ms: u64,
) -> bool {
    me < peer || now_ms.saturating_sub(seen_ms) >= fallback_ms
}

/// Orders the sessions of one pair of devices; both keep the smallest: the one initiated by the lower key,
/// then the one with the smaller handshake hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SessionRank {
    /// The device that initiated it.
    pub initiator: DeviceId,
    /// Its handshake hash.
    pub handshake_hash: [u8; 32],
}

/// A member found on the network, and how to reach it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// The member.
    pub device: DeviceId,
    /// Its addresses, with IPv6 scopes.
    pub addrs: Vec<(IpAddr, Option<u32>)>,
    /// Its port.
    pub port: u16,
    /// What its registration binds into the handshake.
    pub params: HandshakeParams,
    /// Since when it has been seen without a session.
    pub seen_ms: u64,
    /// Not before this time.
    pub next_attempt_ms: u64,
    /// Failed attempts in a row.
    pub failures: u32,
    /// An attempt is running.
    pub connecting: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AddressSeen {
    device: DeviceId,
    hint: [u8; HINT_LEN],
    slot: Slot,
    suspect_until_ms: u64,
}

/// What a device knows about the members it found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PeerBook {
    candidates: BTreeMap<DeviceId, Candidate>,
    addresses: BTreeMap<IpAddr, AddressSeen>,
    member_addresses: BTreeMap<DeviceId, BTreeSet<IpAddr>>,
}

impl PeerBook {
    /// Records that the member `device` was announced at `addr` with `hint` for `slot`, and whether its
    /// announcement may be followed there: not when the address showed another member in the same slot —
    /// someone announcing more than one device from there, such as their own and a replayed one — for
    /// [`SUSPECT_MS`]. Only recognised announcements may be recorded: a stranger's hint must never mark an
    /// address. The same member announced again (a registration renewed at the start of a slot, or after a
    /// network change) is not mistaken for a second device. At most [`MAX_ADDRESSES`] are remembered; the
    /// oldest give way.
    pub fn admit_address(
        &mut self,
        addr: IpAddr,
        device: DeviceId,
        hint: [u8; HINT_LEN],
        slot: Slot,
        now_ms: u64,
    ) -> bool {
        let previous = self.addresses.get(&addr).copied();
        if previous.is_some_and(|seen| now_ms < seen.suspect_until_ms) {
            return false;
        }
        if previous.is_some_and(|seen| seen.device == device && seen.hint == hint) {
            return true;
        }
        let clash = previous.is_some_and(|seen| seen.device != device && seen.slot == slot);
        if previous.is_none() {
            self.make_room(slot, now_ms);
        }
        let suspect_until_ms = if clash {
            now_ms.saturating_add(SUSPECT_MS)
        } else {
            0
        };
        self.addresses.insert(
            addr,
            AddressSeen {
                device,
                hint,
                slot,
                suspect_until_ms,
            },
        );
        !clash
    }

    /// Makes room for one more address: forgets those from slots no longer near `slot` that are not suspect,
    /// then, while still full, the oldest — innocent ones before suspect ones.
    fn make_room(&mut self, slot: Slot, now_ms: u64) {
        if self.addresses.len() < MAX_ADDRESSES {
            return;
        }
        self.addresses
            .retain(|_, seen| seen.slot.is_near(slot) || now_ms < seen.suspect_until_ms);
        while self.addresses.len() >= MAX_ADDRESSES {
            let oldest = self
                .addresses
                .iter()
                .min_by_key(|(_, seen)| {
                    (
                        now_ms < seen.suspect_until_ms,
                        seen.slot,
                        seen.suspect_until_ms,
                    )
                })
                .map(|(addr, _)| *addr);
            let Some(oldest) = oldest else {
                return;
            };
            self.addresses.remove(&oldest);
        }
    }

    /// Records `device` announced at `addrs`. Its seen time is kept while it stays without a session.
    pub fn found(
        &mut self,
        device: DeviceId,
        addrs: Vec<(IpAddr, Option<u32>)>,
        port: u16,
        params: HandshakeParams,
        now_ms: u64,
    ) {
        let (seen_ms, next_attempt_ms, failures, connecting) = self
            .candidates
            .get(&device)
            .map_or((now_ms, now_ms, 0, false), |c| {
                (c.seen_ms, c.next_attempt_ms, c.failures, c.connecting)
            });
        self.candidates.insert(
            device,
            Candidate {
                device,
                addrs,
                port,
                params,
                seen_ms,
                next_attempt_ms,
                failures,
                connecting,
            },
        );
    }

    /// The candidates to connect to now, marked as connecting: members of `members` with no session in
    /// `connected`, not connecting already, past their retry time, and whose turn it is ([`initiates`]).
    pub fn due(
        &mut self,
        me: DeviceId,
        members: &BTreeSet<DeviceId>,
        connected: &BTreeSet<DeviceId>,
        now_ms: u64,
        fallback_ms: u64,
    ) -> Vec<Candidate> {
        let mut due = Vec::new();
        for candidate in self.candidates.values_mut() {
            let ready = members.contains(&candidate.device)
                && !connected.contains(&candidate.device)
                && !candidate.connecting
                && now_ms >= candidate.next_attempt_ms
                && initiates(me, candidate.device, candidate.seen_ms, now_ms, fallback_ms);
            if ready {
                candidate.connecting = true;
                due.push(candidate.clone());
            }
        }
        due
    }

    /// An attempt to `device` failed: the next one waits twice as long as the last, from `retry_min_ms` up
    /// to `retry_max_ms`.
    pub fn failed(&mut self, device: DeviceId, now_ms: u64, retry_min_ms: u64, retry_max_ms: u64) {
        if let Some(candidate) = self.candidates.get_mut(&device) {
            candidate.connecting = false;
            let factor = 1u64 << candidate.failures.min(16);
            candidate.failures = candidate.failures.saturating_add(1);
            let wait = retry_min_ms.saturating_mul(factor).min(retry_max_ms);
            candidate.next_attempt_ms = now_ms.saturating_add(wait);
        }
    }

    /// An attempt to `device` succeeded.
    pub fn connected(&mut self, device: DeviceId) {
        if let Some(candidate) = self.candidates.get_mut(&device) {
            candidate.connecting = false;
            candidate.failures = 0;
        }
    }

    /// The session with `device` ended at `now_ms`: it may be tried again at once, and the role fallback
    /// starts again.
    pub fn ended(&mut self, device: DeviceId, now_ms: u64) {
        if let Some(candidate) = self.candidates.get_mut(&device) {
            candidate.seen_ms = now_ms;
            candidate.next_attempt_ms = now_ms;
        }
    }

    /// Forgets candidates whose registration is not in `now` or next to it.
    pub fn forget_stale(&mut self, now: Slot) {
        self.candidates
            .retain(|_, c| c.connecting || c.params.slot.is_near(now));
    }

    /// Remembers that `device` was seen at `addr`, for the reserved handshake slots.
    pub fn member_seen_at(&mut self, device: DeviceId, addr: IpAddr) {
        let addrs = self.member_addresses.entry(device).or_default();
        if addrs.len() >= MAX_ADDRESSES {
            addrs.clear();
        }
        addrs.insert(addr);
    }

    /// Whether a member was last seen at `addr`.
    #[must_use]
    pub fn is_member_address(&self, addr: IpAddr) -> bool {
        self.member_addresses
            .values()
            .any(|addrs| addrs.contains(&addr))
    }

    /// Forgets the addresses of devices not in `members`.
    pub fn keep_members(&mut self, members: &BTreeSet<DeviceId>) {
        self.member_addresses
            .retain(|device, _| members.contains(device));
        self.candidates.retain(|device, _| members.contains(device));
    }

    /// The candidate for `device`, if found.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn candidate(&self, device: DeviceId) -> Option<&Candidate> {
        self.candidates.get(&device)
    }
}

#[cfg(test)]
mod tests;
