//! Inbound budgets and the signals that pause a peer (H5, T10). Time is passed in.
//!
//! Each peer may send about as fast as a person copies: 60 items a minute with bursts of 20, and
//! 32 MiB of images an hour. A global budget caps all peers together. A peer that deletes or
//! unpins more than 20 items a minute, or whose items push more than a tenth of this device's own
//! items out of the history within an hour, is paused and the user is told. Catch-up sends one
//! peer at most 200 items a day.

use std::collections::{BTreeMap, VecDeque};

use cy_link::DeviceId;

use crate::limits::{CATCH_UP_ITEMS_PER_DAY, DAY_MS};
use crate::op::{OpBody, OpKind};

const MINUTE_MS: u64 = 60 * 1000;
const HOUR_MS: u64 = 60 * MINUTE_MS;
const MIB: u64 = 1024 * 1024;

/// A rate: up to `burst` at once, refilled at `per_period` every `period_ms`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rate {
    /// The most that can be taken at once.
    pub burst: u64,
    /// How much is refilled per period.
    pub per_period: u64,
    /// The period, in milliseconds.
    pub period_ms: u64,
}

/// Items from one peer: 60 a minute, bursts of 20.
pub const PEER_ITEMS: Rate = Rate {
    burst: 20,
    per_period: 60,
    period_ms: MINUTE_MS,
};
/// Image bytes from one peer: 32 MiB an hour.
pub const PEER_IMAGE_BYTES: Rate = Rate {
    burst: 32 * MIB,
    per_period: 32 * MIB,
    period_ms: HOUR_MS,
};
/// Items from all peers together: 240 a minute, bursts of 60.
pub const GLOBAL_ITEMS: Rate = Rate {
    burst: 60,
    per_period: 240,
    period_ms: MINUTE_MS,
};
/// Image bytes from all peers together: 96 MiB an hour.
pub const GLOBAL_IMAGE_BYTES: Rate = Rate {
    burst: 96 * MIB,
    per_period: 96 * MIB,
    period_ms: HOUR_MS,
};

/// Deletes and unpins from one peer within a minute above which it is paused.
pub const MAX_DESTRUCTIVE_PER_MINUTE: u64 = 20;
/// The share of this device's own items (in percent) that one peer's items may push out of the
/// history within an hour before it is paused.
pub const MAX_EVICTED_PERCENT_PER_HOUR: u64 = 10;

/// A token bucket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bucket {
    rate: Rate,
    /// Tokens times `period_ms`, so refills stay exact in integers.
    level: u128,
    last_ms: u64,
}

impl Bucket {
    /// A full bucket at `now_ms`.
    #[must_use]
    pub fn full(rate: Rate, now_ms: u64) -> Self {
        Self {
            rate,
            level: Self::capacity(rate),
            last_ms: now_ms,
        }
    }

    fn capacity(rate: Rate) -> u128 {
        u128::from(rate.burst) * u128::from(rate.period_ms)
    }

    fn refilled(self, now_ms: u64) -> Self {
        let elapsed = now_ms.saturating_sub(self.last_ms);
        let level = self
            .level
            .saturating_add(u128::from(elapsed) * u128::from(self.rate.per_period))
            .min(Self::capacity(self.rate));
        Self {
            level,
            last_ms: self.last_ms.max(now_ms),
            ..self
        }
    }

    /// The bucket after taking `amount` at `now_ms`.
    ///
    /// # Errors
    ///
    /// The refilled bucket, unchanged otherwise, when there is not enough.
    pub fn take(self, amount: u64, now_ms: u64) -> Result<Self, Self> {
        let bucket = self.refilled(now_ms);
        let cost = u128::from(amount) * u128::from(self.rate.period_ms);
        if cost <= bucket.level {
            Ok(Self {
                level: bucket.level - cost,
                ..bucket
            })
        } else {
            Err(bucket)
        }
    }
}

/// Which budget an operation would pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum OverBudget {
    /// The peer's item budget.
    #[error("the device sends items faster than allowed")]
    PeerItems,
    /// The peer's image budget.
    #[error("the device sends more images than allowed")]
    PeerImages,
    /// The budget of all peers together.
    #[error("devices send items faster than allowed")]
    GlobalItems,
    /// The image budget of all peers together.
    #[error("devices send more images than allowed")]
    GlobalImages,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Budget {
    items: Bucket,
    images: Bucket,
}

impl Budget {
    fn full(items: Rate, images: Rate, now_ms: u64) -> Self {
        Self {
            items: Bucket::full(items, now_ms),
            images: Bucket::full(images, now_ms),
        }
    }

    /// The budget after `items` and `image_bytes`; otherwise the refilled budget, unchanged, and
    /// which part ran out.
    fn take(self, items: u64, image_bytes: u64, now_ms: u64) -> Result<Self, (Self, Part)> {
        let refilled = Self {
            items: self.items.refilled(now_ms),
            images: self.images.refilled(now_ms),
        };
        let Ok(item_bucket) = self.items.take(items, now_ms) else {
            return Err((refilled, Part::Items));
        };
        let Ok(image_bucket) = self.images.take(image_bytes, now_ms) else {
            return Err((refilled, Part::Images));
        };
        Ok(Self {
            items: item_bucket,
            images: image_bucket,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Items,
    Images,
}

/// The inbound budgets of every peer and of all of them together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InboundBudget {
    peers: BTreeMap<DeviceId, Budget>,
    global: Budget,
}

impl InboundBudget {
    /// Full budgets at `now_ms`.
    #[must_use]
    pub fn new(now_ms: u64) -> Self {
        Self {
            peers: BTreeMap::new(),
            global: Budget::full(GLOBAL_ITEMS, GLOBAL_IMAGE_BYTES, now_ms),
        }
    }

    /// Takes what `op` from `peer` costs at `now_ms`: pushes, uses and redirects count as items,
    /// pushed images by their bytes. Deletes, clears and pins are watched by [`PauseWatch`]
    /// instead. An operation over budget is not applied and its sequence number is not
    /// advanced, so catch-up brings it later.
    ///
    /// # Errors
    ///
    /// [`OverBudget`] when the peer's or the global budget would be passed; nothing is taken then.
    pub fn admit(&mut self, peer: DeviceId, op: &OpBody, now_ms: u64) -> Result<(), OverBudget> {
        let items = u64::from(matches!(
            op.kind(),
            OpKind::Push | OpKind::Touch | OpKind::Redirect
        ));
        let image_bytes = op.image_bytes();
        let peer_budget = self
            .peers
            .get(&peer)
            .copied()
            .unwrap_or_else(|| Budget::full(PEER_ITEMS, PEER_IMAGE_BYTES, now_ms));
        let peer_after = match peer_budget.take(items, image_bytes, now_ms) {
            Ok(after) => after,
            Err((refilled, part)) => {
                self.peers.insert(peer, refilled);
                return Err(match part {
                    Part::Items => OverBudget::PeerItems,
                    Part::Images => OverBudget::PeerImages,
                });
            }
        };
        match self.global.take(items, image_bytes, now_ms) {
            Ok(after) => {
                self.global = after;
                self.peers.insert(peer, peer_after);
                Ok(())
            }
            Err((refilled, part)) => {
                self.global = refilled;
                Err(match part {
                    Part::Items => OverBudget::GlobalItems,
                    Part::Images => OverBudget::GlobalImages,
                })
            }
        }
    }
}

/// Why a peer is paused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PauseReason {
    /// More than [`MAX_DESTRUCTIVE_PER_MINUTE`] deletes or unpins in a minute.
    #[error("the device deleted or unpinned many items at once")]
    ManyDeletes,
    /// Its items pushed more than [`MAX_EVICTED_PERCENT_PER_HOUR`] percent of this device's own
    /// items out of the history within an hour.
    #[error("the device's items pushed this device's own items out of the history")]
    EvictsLocalHistory,
}

/// Counts within a sliding time window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Window {
    events: VecDeque<(u64, u64)>,
}

impl Window {
    /// The total within `span_ms` before `now_ms`, after adding `count` at `now_ms`.
    fn add(&mut self, count: u64, now_ms: u64, span_ms: u64) -> u64 {
        let start = now_ms.saturating_sub(span_ms);
        while self.events.front().is_some_and(|(at, _)| *at <= start) {
            self.events.pop_front();
        }
        if count > 0 {
            self.events.push_back((now_ms, count));
        }
        self.events.iter().map(|(_, n)| n).sum()
    }
}

/// Watches each peer for the patterns that pause it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PauseWatch {
    destructive: BTreeMap<DeviceId, Window>,
    evictions: BTreeMap<DeviceId, Window>,
}

impl PauseWatch {
    /// Notes an applied operation from `peer`; a reason to pause when it deletes or unpins too
    /// much. A clear counts once.
    pub fn note_op(&mut self, peer: DeviceId, op: &OpBody, now_ms: u64) -> Option<PauseReason> {
        if !op.is_destructive() {
            return None;
        }
        let total = self
            .destructive
            .entry(peer)
            .or_default()
            .add(1, now_ms, MINUTE_MS);
        (total > MAX_DESTRUCTIVE_PER_MINUTE).then_some(PauseReason::ManyDeletes)
    }

    /// Notes that `peer`'s items pushed `evicted` of this device's own items out of the history,
    /// which now holds `own_remaining` of them; a reason to pause when that passes
    /// [`MAX_EVICTED_PERCENT_PER_HOUR`] within an hour.
    pub fn note_evictions(
        &mut self,
        peer: DeviceId,
        evicted: u64,
        own_remaining: u64,
        now_ms: u64,
    ) -> Option<PauseReason> {
        let total = self
            .evictions
            .entry(peer)
            .or_default()
            .add(evicted, now_ms, HOUR_MS);
        let before = own_remaining.saturating_add(total);
        let over = total.saturating_mul(100) > before.saturating_mul(MAX_EVICTED_PERCENT_PER_HOUR);
        (total > 0 && over).then_some(PauseReason::EvictsLocalHistory)
    }
}

/// How many items catch-up may still send each peer within a day.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CatchUpAllowance {
    sent: BTreeMap<DeviceId, Window>,
}

impl CatchUpAllowance {
    /// Items `peer` may still receive in catch-up at `now_ms`.
    pub fn remaining(&mut self, peer: DeviceId, now_ms: u64) -> u64 {
        let sent = self.sent.entry(peer).or_default().add(0, now_ms, DAY_MS);
        CATCH_UP_ITEMS_PER_DAY.saturating_sub(sent)
    }

    /// Notes that `items` were sent to `peer` in catch-up at `now_ms`.
    pub fn record(&mut self, peer: DeviceId, items: u64, now_ms: u64) {
        self.sent
            .entry(peer)
            .or_default()
            .add(items, now_ms, DAY_MS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bucket_refills_at_its_rate_up_to_its_burst() {
        let bucket = Bucket::full(PEER_ITEMS, 0);

        let empty = bucket.take(20, 0).unwrap();
        let refused = empty.take(1, 500).unwrap_err();
        let one = empty.take(1, 1_000).unwrap();
        let capped = empty.take(21, 10 * MINUTE_MS);

        assert_eq!(refused.level, 500 * 60);
        assert_eq!(one.level, 0);
        assert!(capped.is_err());
        assert!(empty.take(20, 10 * MINUTE_MS).is_ok());
    }

    #[test]
    fn a_clock_going_back_refills_nothing() {
        let bucket = Bucket::full(PEER_ITEMS, 10_000).take(20, 10_000).unwrap();

        assert!(bucket.take(1, 5_000).is_err());
    }
}
