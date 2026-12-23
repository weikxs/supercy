//! Hybrid logical clocks: timestamps that order events across devices even when wall clocks disagree.

use serde::{Deserialize, Serialize};

/// Length of the [`Hlc::to_bytes`] encoding.
pub const HLC_ENCODED_LEN: usize = 20;

/// The largest counter a stamp carries (counters stay below 2^16). A clock that would pass it moves
/// to the next millisecond instead, so stamps keep increasing and a peer cannot exhaust the counter.
pub const MAX_HLC_COUNTER: u32 = 0xFFFF;

/// Identifies a device inside clocks and items (8 bytes derived from its identity).
#[derive(
    Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default, Serialize, Deserialize,
)]
pub struct DeviceTag(pub [u8; 8]);

/// A hybrid logical clock stamp: physical milliseconds, a counter for events within the same
/// millisecond, and the device. Ordered by `(wall_ms, counter, device)`, so stamps from different
/// devices never tie.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub struct Hlc {
    wall_ms: u64,
    counter: u32,
    device: DeviceTag,
}

impl Hlc {
    /// A stamp from its parts.
    #[must_use]
    pub const fn new(wall_ms: u64, counter: u32, device: DeviceTag) -> Self {
        Self {
            wall_ms,
            counter,
            device,
        }
    }

    /// Physical time in milliseconds since the Unix epoch.
    #[must_use]
    pub const fn wall_ms(&self) -> u64 {
        self.wall_ms
    }

    /// Counter for events in the same millisecond.
    #[must_use]
    pub const fn counter(&self) -> u32 {
        self.counter
    }

    /// The device that issued the stamp.
    #[must_use]
    pub const fn device(&self) -> DeviceTag {
        self.device
    }

    /// Big-endian encoding whose byte order equals the stamp order, so storage can sort by it.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; HLC_ENCODED_LEN] {
        let mut out = [0u8; HLC_ENCODED_LEN];
        out[..8].copy_from_slice(&self.wall_ms.to_be_bytes());
        out[8..12].copy_from_slice(&self.counter.to_be_bytes());
        out[12..].copy_from_slice(&self.device.0);
        out
    }

    /// Decodes [`Hlc::to_bytes`]; `None` when the length is wrong.
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let bytes: &[u8; HLC_ENCODED_LEN] = bytes.try_into().ok()?;
        let (wall, rest) = bytes.split_at(8);
        let (counter, device) = rest.split_at(4);
        Some(Self {
            wall_ms: u64::from_be_bytes(wall.try_into().ok()?),
            counter: u32::from_be_bytes(counter.try_into().ok()?),
            device: DeviceTag(device.try_into().ok()?),
        })
    }
}

/// Issues stamps for one device. The clock is a value: [`HlcClock::tick`] returns the next clock
/// together with the stamp.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct HlcClock {
    last: Hlc,
}

impl HlcClock {
    /// A clock for `device` that has issued nothing yet.
    #[must_use]
    pub const fn new(device: DeviceTag) -> Self {
        Self {
            last: Hlc::new(0, 0, device),
        }
    }

    /// A clock that continues after `last` (for example the newest stamp in storage).
    #[must_use]
    pub const fn resume(last: Hlc) -> Self {
        Self { last }
    }

    /// The last stamp issued.
    #[must_use]
    pub const fn last(&self) -> Hlc {
        self.last
    }

    /// The next stamp for a local event at physical time `now_ms`. Stamps always increase, even
    /// when the wall clock goes backwards; when the counter would pass [`MAX_HLC_COUNTER`] the stamp
    /// moves to the next millisecond instead.
    #[must_use]
    pub fn tick(self, now_ms: u64) -> (Self, Hlc) {
        let stamp = after(self.last, now_ms);
        (Self { last: stamp }, stamp)
    }

    /// The clock after receiving `remote` at physical time `now_ms`, and the stamp of that receive
    /// event: later than every stamp issued here, later than `remote`, and at least `now_ms`.
    /// Callers check `remote` against their own wall clock first (sync refuses stamps far ahead).
    #[must_use]
    pub fn observe(self, remote: Hlc, now_ms: u64) -> (Self, Hlc) {
        let device = self.last.device;
        let latest = if (remote.wall_ms, remote.counter) > (self.last.wall_ms, self.last.counter) {
            Hlc::new(remote.wall_ms, remote.counter, device)
        } else {
            self.last
        };
        let stamp = after(latest, now_ms);
        (Self { last: stamp }, stamp)
    }

    /// Like [`HlcClock::observe`], but the clock adopts at most `max_ahead_ms` beyond `now_ms`
    /// of the remote wall time: a remote stamp further ahead moves this clock only to
    /// `now_ms + max_ahead_ms`.
    ///
    /// A peer may stamp an operation ahead of this device's wall clock (sync accepts item
    /// operations up to ten minutes ahead). Adopting that time as is would stamp every later
    /// local event, deletes and clears included, that far ahead too, and other devices refuse
    /// deletes and clears stamped more than a few seconds ahead. With the bound, a remote stamp
    /// pushes this clock no further than what a receiver accepts for a delete. Stamps this clock
    /// issues still always increase; an event that must order after a particular remote stamp
    /// (a delete after that item's last use) observes that stamp itself first.
    #[must_use]
    pub fn observe_bounded(self, remote: Hlc, now_ms: u64, max_ahead_ms: u64) -> (Self, Hlc) {
        let bound = now_ms.saturating_add(max_ahead_ms);
        let remote = if remote.wall_ms > bound {
            Hlc::new(bound, 0, remote.device)
        } else {
            remote
        };
        self.observe(remote, now_ms)
    }
}

/// The first stamp of `last`'s device after `last`, at physical time `now_ms`.
fn after(last: Hlc, now_ms: u64) -> Hlc {
    let device = last.device;
    if now_ms > last.wall_ms {
        Hlc::new(now_ms, 0, device)
    } else if last.counter < MAX_HLC_COUNTER {
        Hlc::new(last.wall_ms, last.counter + 1, device)
    } else {
        Hlc::new(last.wall_ms.saturating_add(1), 0, device)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const DEMO_DEVICE: DeviceTag = DeviceTag([1; 8]);

    #[test]
    fn tick_follows_the_wall_clock() {
        let clock = HlcClock::new(DEMO_DEVICE);

        let (clock, first) = clock.tick(1_000);
        let (_, second) = clock.tick(2_000);

        assert_eq!(first, Hlc::new(1_000, 0, DEMO_DEVICE));
        assert_eq!(second, Hlc::new(2_000, 0, DEMO_DEVICE));
    }

    #[test]
    fn tick_never_goes_backwards_when_the_wall_clock_does() {
        let (clock, first) = HlcClock::new(DEMO_DEVICE).tick(5_000);

        let (clock, second) = clock.tick(4_000);
        let (_, third) = clock.tick(5_000);

        assert!(first < second && second < third);
        assert_eq!(second.wall_ms(), 5_000);
        assert_eq!(third.counter(), 2);
    }

    #[test]
    fn resume_continues_after_the_given_stamp() {
        let stored = Hlc::new(9_000, 3, DEMO_DEVICE);

        let (_, next) = HlcClock::resume(stored).tick(1_000);

        assert!(next > stored);
        assert_eq!(HlcClock::resume(stored).last(), stored);
    }

    #[test]
    fn counter_overflow_moves_to_the_next_millisecond() {
        let full = Hlc::new(7_000, MAX_HLC_COUNTER, DEMO_DEVICE);
        let beyond = Hlc::new(7_000, u32::MAX, DEMO_DEVICE);

        let (_, next) = HlcClock::resume(full).tick(7_000);
        let (_, after_beyond) = HlcClock::resume(beyond).tick(1_000);

        assert_eq!(next, Hlc::new(7_001, 0, DEMO_DEVICE));
        assert_eq!(after_beyond, Hlc::new(7_001, 0, DEMO_DEVICE));
    }

    #[test]
    fn observe_moves_past_the_remote_stamp() {
        let other = DeviceTag([9; 8]);
        let (clock, local) = HlcClock::new(DEMO_DEVICE).tick(1_000);

        let (clock, seen) = clock.observe(Hlc::new(5_000, 3, other), 2_000);
        let (_, next) = clock.tick(2_000);

        assert!(seen > local);
        assert_eq!(seen, Hlc::new(5_000, 4, DEMO_DEVICE));
        assert!(next > seen);
    }

    #[test]
    fn observe_follows_the_wall_clock_when_it_is_ahead() {
        let other = DeviceTag([9; 8]);

        let (_, seen) = HlcClock::new(DEMO_DEVICE).observe(Hlc::new(5_000, 3, other), 9_000);
        let (_, older) =
            HlcClock::resume(Hlc::new(8_000, 2, DEMO_DEVICE)).observe(Hlc::new(5_000, 3, other), 1);

        assert_eq!(seen, Hlc::new(9_000, 0, DEMO_DEVICE));
        assert_eq!(older, Hlc::new(8_000, 3, DEMO_DEVICE));
    }

    #[test]
    fn observe_at_a_full_counter_moves_to_the_next_millisecond() {
        let other = DeviceTag([9; 8]);

        let (_, seen) =
            HlcClock::new(DEMO_DEVICE).observe(Hlc::new(5_000, MAX_HLC_COUNTER, other), 10);

        assert_eq!(seen, Hlc::new(5_001, 0, DEMO_DEVICE));
    }

    #[test]
    fn observe_bounded_adopts_no_more_than_the_bound_ahead() {
        let other = DeviceTag([9; 8]);
        let now = 100_000;
        let pushed = Hlc::new(now + 9 * 60 * 1000, 0, other);
        let near = Hlc::new(now + 3_000, 7, other);

        let (clock, seen) = HlcClock::new(DEMO_DEVICE).observe_bounded(pushed, now, 5_000);
        let (_, next) = clock.tick(now + 1);
        let (_, near_seen) = HlcClock::new(DEMO_DEVICE).observe_bounded(near, now, 5_000);

        assert_eq!(seen, Hlc::new(now + 5_000, 1, DEMO_DEVICE));
        assert!(next > seen && next.wall_ms() <= now + 5_000);
        // A stamp within the bound is observed as `observe` would.
        assert_eq!(near_seen, Hlc::new(now + 3_000, 8, DEMO_DEVICE));
    }

    #[test]
    fn observe_bounded_never_goes_backwards() {
        let other = DeviceTag([9; 8]);
        let ahead = Hlc::new(50_000, 4, DEMO_DEVICE);

        let (_, seen) =
            HlcClock::resume(ahead).observe_bounded(Hlc::new(90_000, 0, other), 1_000, 5_000);

        assert!(seen > ahead);
    }

    #[test]
    fn from_bytes_rejects_wrong_lengths() {
        assert_eq!(Hlc::from_bytes(&[0; 3]), None);
    }

    proptest! {
        #[test]
        fn encoding_round_trips_and_keeps_order(
            a in (any::<u64>(), any::<u32>(), any::<[u8; 8]>()),
            b in (any::<u64>(), any::<u32>(), any::<[u8; 8]>()),
        ) {
            let a = Hlc::new(a.0, a.1, DeviceTag(a.2));
            let b = Hlc::new(b.0, b.1, DeviceTag(b.2));

            prop_assert_eq!(Hlc::from_bytes(&a.to_bytes()), Some(a));
            prop_assert_eq!(a.cmp(&b), a.to_bytes().cmp(&b.to_bytes()));
            prop_assert_eq!(a.device(), DeviceTag(a.to_bytes()[12..].try_into().unwrap()));
        }
    }
}
