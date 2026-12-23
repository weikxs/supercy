//! Inbound budgets and the signals that pause a peer (H5, T10). Time is passed in.
//!
//! Each peer may send about as fast as a person copies: 60 items a minute with bursts of 20, and
//! 32 MiB of images an hour. Every other operation (deletes, clears, pins) costs too, from a
//! budget of its own of 120 a minute with bursts of 60, so a stream of operations that carry no
//! item still cannot write without bound. A global budget caps all peers together. A peer that
//! deletes, unpins or folds away more than 20 items a minute, or whose items push more than a
//! tenth of this device's own items out of the history within an hour, is paused and the user is
//! told. Catch-up sends one peer at most 200 items a day, and answers at most
//! [`CATCH_UP_REQUESTS`] of its requests.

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

/// Deletes, clears, pins and unpins from one peer: 120 a minute, bursts of 60. The burst is above
/// [`MAX_DESTRUCTIVE_PER_MINUTE`], so a mass delete pauses the peer before it is throttled.
pub const PEER_OPS: Rate = Rate {
    burst: 60,
    per_period: 120,
    period_ms: MINUTE_MS,
};
/// Deletes, clears, pins and unpins from all peers together: 480 a minute, bursts of 120.
pub const GLOBAL_OPS: Rate = Rate {
    burst: 120,
    per_period: 480,
    period_ms: MINUTE_MS,
};
/// Catch-up requests (and hellos) one peer may send: 30 a minute, bursts of 16. A request makes
/// this device read its operation log and send up to a full batch, so they are rationed; a
/// receiver asks again only after a batch arrived or a while passed, which stays well within
/// this.
pub const CATCH_UP_REQUESTS: Rate = Rate {
    burst: 16,
    per_period: 30,
    period_ms: MINUTE_MS,
};
/// Requests past [`CATCH_UP_REQUESTS`] that are left unanswered before the peer counts as
/// misbehaving: four times as many. An honest peer may ask more often than it should after a
/// run of gaps or reconnections; only one that keeps asking far beyond that has its session
/// closed.
pub const IGNORED_CATCH_UP_REQUESTS: Rate = Rate {
    burst: 64,
    per_period: 120,
    period_ms: MINUTE_MS,
};

/// Deletes, unpins and folds from one peer within a minute above which it is paused.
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
    /// The peer's budget for deletes, clears and pins.
    #[error("the device sends changes faster than allowed")]
    PeerOps,
    /// The budget of all peers together.
    #[error("devices send items faster than allowed")]
    GlobalItems,
    /// The budget of all peers together for deletes, clears and pins.
    #[error("devices send changes faster than allowed")]
    GlobalOps,
    /// The image budget of all peers together.
    #[error("devices send more images than allowed")]
    GlobalImages,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Budget {
    items: Bucket,
    images: Bucket,
    ops: Bucket,
}

/// What one operation costs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cost {
    items: u64,
    image_bytes: u64,
    ops: u64,
}

impl Cost {
    /// Pushes, uses and redirects count as items, pushed images by their bytes; deletes, clears
    /// and pins count against the operations budget. Every operation costs something.
    fn of(op: &OpBody) -> Self {
        let is_item = matches!(op.kind(), OpKind::Push | OpKind::Touch | OpKind::Redirect);
        Self {
            items: u64::from(is_item),
            image_bytes: op.image_bytes(),
            ops: u64::from(!is_item),
        }
    }
}

impl Budget {
    fn full(items: Rate, images: Rate, ops: Rate, now_ms: u64) -> Self {
        Self {
            items: Bucket::full(items, now_ms),
            images: Bucket::full(images, now_ms),
            ops: Bucket::full(ops, now_ms),
        }
    }

    /// The budget refilled up to `now_ms`, nothing taken.
    fn refilled(self, now_ms: u64) -> Self {
        Self {
            items: self.items.refilled(now_ms),
            images: self.images.refilled(now_ms),
            ops: self.ops.refilled(now_ms),
        }
    }

    /// The budget after `cost`; otherwise which part ran out (the caller keeps
    /// [`Budget::refilled`] then).
    fn take(self, cost: Cost, now_ms: u64) -> Result<Self, Part> {
        let Ok(item_bucket) = self.items.take(cost.items, now_ms) else {
            return Err(Part::Items);
        };
        let Ok(image_bucket) = self.images.take(cost.image_bytes, now_ms) else {
            return Err(Part::Images);
        };
        let Ok(op_bucket) = self.ops.take(cost.ops, now_ms) else {
            return Err(Part::Ops);
        };
        Ok(Self {
            items: item_bucket,
            images: image_bucket,
            ops: op_bucket,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Items,
    Images,
    Ops,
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
            global: Budget::full(GLOBAL_ITEMS, GLOBAL_IMAGE_BYTES, GLOBAL_OPS, now_ms),
        }
    }

    /// Takes what `op` from `peer` costs at `now_ms`: pushes, uses and redirects count as items,
    /// pushed images by their bytes, and deletes, clears and pins against the operations budget
    /// (a mass delete is also watched by [`PauseWatch`]). An operation over budget is not
    /// applied and its sequence number is not advanced, so catch-up brings it later.
    ///
    /// # Errors
    ///
    /// [`OverBudget`] when the peer's or the global budget would be passed; nothing is taken then.
    pub fn admit(&mut self, peer: DeviceId, op: &OpBody, now_ms: u64) -> Result<(), OverBudget> {
        let cost = Cost::of(op);
        let peer_budget = self
            .peers
            .get(&peer)
            .copied()
            .unwrap_or_else(|| Budget::full(PEER_ITEMS, PEER_IMAGE_BYTES, PEER_OPS, now_ms));
        let peer_after = match peer_budget.take(cost, now_ms) {
            Ok(after) => after,
            Err(part) => {
                self.peers.insert(peer, peer_budget.refilled(now_ms));
                return Err(match part {
                    Part::Items => OverBudget::PeerItems,
                    Part::Images => OverBudget::PeerImages,
                    Part::Ops => OverBudget::PeerOps,
                });
            }
        };
        match self.global.take(cost, now_ms) {
            Ok(after) => {
                self.global = after;
                self.peers.insert(peer, peer_after);
                Ok(())
            }
            Err(part) => {
                self.global = self.global.refilled(now_ms);
                Err(match part {
                    Part::Items => OverBudget::GlobalItems,
                    Part::Images => OverBudget::GlobalImages,
                    Part::Ops => OverBudget::GlobalOps,
                })
            }
        }
    }
}

/// Why a peer is paused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PauseReason {
    /// More than [`MAX_DESTRUCTIVE_PER_MINUTE`] deletes, unpins or folds in a minute.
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
    /// Notes one destructive operation from `peer` (see [`OpBody::is_destructive`]); a reason to
    /// pause when there were too many within a minute.
    pub fn note_destructive(&mut self, peer: DeviceId, now_ms: u64) -> Option<PauseReason> {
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

/// What becomes of a catch-up request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestAdmission {
    /// Within [`CATCH_UP_REQUESTS`]: answer it.
    Answer,
    /// Over it, within [`IGNORED_CATCH_UP_REQUESTS`]: leave it unanswered (the peer asks again
    /// later).
    Ignore,
    /// Far over it: the peer misbehaves; close its session.
    Refuse,
}

/// The catch-up requests each peer may still send ([`CATCH_UP_REQUESTS`]), and how many more
/// are left unanswered before its session is closed ([`IGNORED_CATCH_UP_REQUESTS`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CatchUpRequests {
    peers: BTreeMap<DeviceId, (Bucket, Bucket)>,
}

impl CatchUpRequests {
    /// Takes one request from `peer` at `now_ms`.
    pub fn admit(&mut self, peer: DeviceId, now_ms: u64) -> RequestAdmission {
        let (answered, ignored) = self.peers.get(&peer).copied().unwrap_or_else(|| {
            (
                Bucket::full(CATCH_UP_REQUESTS, now_ms),
                Bucket::full(IGNORED_CATCH_UP_REQUESTS, now_ms),
            )
        });
        let (buckets, admission) = match answered.take(1, now_ms) {
            Ok(answered) => ((answered, ignored), RequestAdmission::Answer),
            Err(answered) => match ignored.take(1, now_ms) {
                Ok(ignored) => ((answered, ignored), RequestAdmission::Ignore),
                Err(ignored) => ((answered, ignored), RequestAdmission::Refuse),
            },
        };
        self.peers.insert(peer, buckets);
        admission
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
    fn every_operation_costs_something() {
        let peer = DeviceId([1; 32]);
        let at = cy_model::Hlc::new(1_000, 0, cy_model::DeviceTag([1; 8]));
        let id = cy_model::ItemId::from_bytes([7; 16]);
        let pin = OpBody::Pin {
            id,
            pinned: true,
            at,
        };
        let mut budget = InboundBudget::new(0);

        for n in 0..PEER_OPS.burst {
            assert_eq!(budget.admit(peer, &pin, 0), Ok(()), "pin {n}");
        }

        assert_eq!(budget.admit(peer, &pin, 0), Err(OverBudget::PeerOps));
        assert_eq!(Cost::of(&OpBody::Clear { watermark: at }).ops, 1);
        assert_eq!(Cost::of(&OpBody::Delete { id, at }).ops, 1);
        assert_eq!(Cost::of(&pin).items, 0);
    }

    #[test]
    fn redirects_count_toward_a_mass_delete() {
        let peer = DeviceId([1; 32]);
        let at = cy_model::Hlc::new(1_000, 0, cy_model::DeviceTag([1; 8]));
        let redirect = OpBody::Redirect {
            from: cy_model::ItemId::from_bytes([7; 16]),
            to: cy_model::ItemId::from_bytes([8; 16]),
            at,
        };
        let mut watch = PauseWatch::default();
        // Well after the epoch: a window starting before 0 would drop events at 0.
        let now = 10 * MINUTE_MS;

        assert!(redirect.is_destructive());
        for n in 0..MAX_DESTRUCTIVE_PER_MINUTE {
            assert_eq!(watch.note_destructive(peer, now), None, "redirect {n}");
        }

        assert_eq!(
            watch.note_destructive(peer, now),
            Some(PauseReason::ManyDeletes)
        );
    }

    #[test]
    fn catch_up_requests_are_rationed_per_peer() {
        let mut requests = CatchUpRequests::default();
        let (peer, other) = (DeviceId([1; 32]), DeviceId([2; 32]));

        for n in 0..CATCH_UP_REQUESTS.burst {
            assert_eq!(requests.admit(peer, 0), RequestAdmission::Answer, "{n}");
        }
        for n in 0..IGNORED_CATCH_UP_REQUESTS.burst {
            assert_eq!(requests.admit(peer, 0), RequestAdmission::Ignore, "{n}");
        }

        assert_eq!(requests.admit(peer, 0), RequestAdmission::Refuse);
        assert_eq!(requests.admit(other, 0), RequestAdmission::Answer);
        assert_eq!(
            requests.admit(peer, MINUTE_MS / CATCH_UP_REQUESTS.per_period),
            RequestAdmission::Answer
        );
    }

    #[test]
    fn a_clock_going_back_refills_nothing() {
        let bucket = Bucket::full(PEER_ITEMS, 10_000).take(20, 10_000).unwrap();

        assert!(bucket.take(1, 5_000).is_err());
    }
}
