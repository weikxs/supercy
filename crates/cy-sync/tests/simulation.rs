//! A deterministic simulation of three and four devices: random copies, uses, deletes, pins and
//! clears, with partitions, reconnects and catch-up, through the whole receive path (wire
//! format, checks, merge). Once every device has heard from every other, all of them show the
//! same history.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "tests fail loudly"
)]

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::{GROUP, Members, device, key, members, text};
use cy_filter::FilterPolicy;
use cy_link::Identity;
use cy_model::{Hlc, HlcClock, ItemId};
use cy_sync::{
    CatchUpAllowance, Delivery, LocalView, MemoryView, Message, OpAuthor, OpBody, PinState,
    Reassembler, ReceiveContext, ReceiveCursor, SignedOp, VerifiedOp, build_catch_up, merge,
    validate,
};

/// Start of simulated time.
const START_MS: u64 = 1_700_000_000_000;
/// Different contents copied, so devices often copy the same thing.
const CONTENTS: u64 = 6;
const STEPS: usize = 300;
const SEEDS: u64 = 40;

/// A small deterministic generator (xorshift64*).
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }

    fn index(&mut self, len: usize) -> usize {
        usize::try_from(self.below(u64::try_from(len).unwrap())).unwrap()
    }
}

struct Device {
    identity: Identity,
    view: MemoryView,
    clock: HlcClock,
    author: OpAuthor,
    log: Vec<SignedOp>,
    cursor: ReceiveCursor,
    /// Items this device may still send each peer in catch-up.
    allowance: CatchUpAllowance,
    /// How far this device's wall clock is ahead of the simulation's.
    skew_ms: u64,
}

struct Sim {
    devices: Vec<Device>,
    members: Members,
    policy: FilterPolicy,
    down: BTreeSet<(usize, usize)>,
    now_ms: u64,
    rng: Rng,
}

impl Sim {
    fn new(count: u8, seed: u64) -> Self {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let identities: Vec<Identity> = (1..=count).map(device).collect();
        let members = members(&identities.iter().collect::<Vec<_>>());
        let devices = identities
            .into_iter()
            .zip(1u8..)
            .map(|(identity, n)| {
                let tag = cy_link::identity::device_tag(identity.device_id());
                Device {
                    identity,
                    view: MemoryView::new(key(n)),
                    clock: HlcClock::new(tag),
                    author: OpAuthor::new(),
                    log: Vec::new(),
                    cursor: ReceiveCursor::new(),
                    allowance: CatchUpAllowance::default(),
                    skew_ms: rng.below(2_000),
                }
            })
            .collect();
        Self {
            devices,
            members,
            policy: FilterPolicy::default(),
            down: BTreeSet::new(),
            now_ms: START_MS,
            rng,
        }
    }

    fn device_now(&self, d: usize) -> u64 {
        self.now_ms + self.devices[d].skew_ms
    }

    /// A local change on device `d`: stamped, signed, logged and merged like any operation.
    fn local(&mut self, d: usize, body: impl FnOnce(Hlc) -> OpBody) {
        let now = self.device_now(d);
        let device = &mut self.devices[d];
        let (clock, stamp) = device.clock.tick(now);
        device.clock = clock;
        let (author, op) = device.author.issue(&device.identity, &GROUP, body(stamp));
        device.author = author;
        device.log.push(op.clone());
        let instructions = merge(&device.view, VerifiedOp::own(op), now).unwrap();
        device.view.apply(instructions);
    }

    fn copy(&mut self, d: usize) {
        let content = text(&format!("demo-{}", self.rng.below(CONTENTS)));
        let view = &self.devices[d].view;
        let fingerprint = view.fingerprint(std::slice::from_ref(&content)).unwrap();
        match view.find_by_fingerprint(&fingerprint) {
            Some(entry) => self.local(d, |at| OpBody::Touch {
                id: entry.id,
                last_used: at,
            }),
            None => {
                let mut bytes = [0u8; 16];
                bytes[..8].copy_from_slice(&self.rng.next_u64().to_be_bytes());
                bytes[8..].copy_from_slice(&self.rng.next_u64().to_be_bytes());
                let id = ItemId::from_bytes(bytes);
                self.local(d, |at| OpBody::Push {
                    id,
                    last_used: at,
                    reps: vec![content],
                });
            }
        }
    }

    fn pick_visible(&mut self, d: usize) -> Option<(ItemId, bool)> {
        let visible = self.devices[d].view.visible();
        if visible.is_empty() {
            return None;
        }
        let (id, item) = visible[self.rng.index(visible.len())];
        Some((id, item.state.is_pinned()))
    }

    fn step(&mut self) {
        self.now_ms += self.rng.below(1_500);
        let d = self.rng.index(self.devices.len());
        match self.rng.below(12) {
            0..=3 => self.copy(d),
            4 => {
                if let Some((id, _)) = self.pick_visible(d) {
                    self.local(d, |at| OpBody::Touch { id, last_used: at });
                }
            }
            5 => {
                if let Some((id, _)) = self.pick_visible(d) {
                    self.local(d, |at| OpBody::Delete { id, at });
                }
            }
            6 => {
                if let Some((id, pinned)) = self.pick_visible(d) {
                    self.local(d, |at| OpBody::Pin {
                        id,
                        pinned: !pinned,
                        at,
                    });
                }
            }
            7 if self.rng.below(4) == 0 => self.local(d, |watermark| OpBody::Clear { watermark }),
            8 => {
                let other = self.rng.index(self.devices.len());
                let link = (d.min(other), d.max(other));
                if !self.down.remove(&link) {
                    self.down.insert(link);
                }
            }
            _ => {
                let to = self.rng.index(self.devices.len());
                let count = self.rng.index(6) + 1;
                if self.rng.below(3) == 0 {
                    self.catch_up(d, to);
                } else {
                    self.deliver(d, to, count);
                }
            }
        }
    }

    fn is_up(&self, from: usize, to: usize) -> bool {
        from != to && !self.down.contains(&(from.min(to), from.max(to)))
    }

    /// Receives `op` on device `to` through the wire format and the checks.
    fn receive(&mut self, to: usize, op: SignedOp, delivery: Delivery) {
        let now = self.device_now(to);
        let decoded = match Message::decode(&Message::Op(op).encode()).unwrap() {
            Message::Op(op) => op,
            other => panic!("unexpected {other:?}"),
        };
        let author = decoded.author;
        let seq = decoded.seq;
        let stamp = decoded.body.stamp();
        let context = ReceiveContext {
            group_id: &GROUP,
            members: &self.members,
            policy: &self.policy,
            now_ms: now,
            delivery,
        };
        let verified = validate(decoded, &context).unwrap();
        let device = &mut self.devices[to];
        let instructions = merge(&device.view, verified, now).unwrap();
        device.view.apply(instructions);
        device.clock = device.clock.observe(stamp, now).0;
        device.cursor = device.cursor.clone().advanced(author, seq);
    }

    /// Live delivery of up to `count` of `from`'s next operations to `to`.
    fn deliver(&mut self, from: usize, to: usize, count: usize) {
        if !self.is_up(from, to) {
            return;
        }
        let author = self.devices[from].identity.device_id();
        let after = self.devices[to].cursor.received(author);
        let ops: Vec<SignedOp> = self.devices[from]
            .log
            .iter()
            .filter(|op| op.seq > after)
            .take(count)
            .cloned()
            .collect();
        for op in ops {
            self.receive(to, op, Delivery::Live);
        }
    }

    /// One catch-up round from `from` to `to`, its batch sent through chunks when large.
    fn catch_up(&mut self, from: usize, to: usize) {
        if !self.is_up(from, to) {
            return;
        }
        let now = self.device_now(from);
        let peer = self.devices[to].identity.device_id();
        let author = self.devices[from].identity.device_id();
        let after = self.devices[to].cursor.received(author);
        let allowance = self.devices[from].allowance.remaining(peer, now);
        let batch = build_catch_up(&self.devices[from].log, after, allowance, now, &|_| false);
        let pushes = batch
            .ops
            .iter()
            .filter(|op| matches!(op.body, OpBody::Push { .. }))
            .count();
        self.devices[from]
            .allowance
            .record(peer, u64::try_from(pushes).unwrap(), now);
        let message = Message::CatchUpBatch(batch);
        let mut reassembler = Reassembler::default();
        let mut received = None;
        for frame in message.frames().unwrap() {
            received = match Message::decode(&frame).unwrap() {
                Message::Chunk(chunk) => reassembler.push(chunk).unwrap(),
                whole => Some(whole),
            };
        }
        let Some(Message::CatchUpBatch(batch)) = received else {
            panic!("expected a catch-up batch");
        };
        for op in batch.ops {
            self.receive(to, op, Delivery::CatchUp);
        }
        let device = &mut self.devices[to];
        device.cursor = device.cursor.clone().advanced(author, batch.through_seq);
    }

    /// Heals every link and delivers everything, alternating live delivery and catch-up.
    fn settle(&mut self) {
        self.down.clear();
        let count = self.devices.len();
        loop {
            let before: Vec<ReceiveCursor> =
                self.devices.iter().map(|d| d.cursor.clone()).collect();
            for from in 0..count {
                for to in 0..count {
                    if (from + to) % 2 == 0 {
                        self.catch_up(from, to);
                    }
                    self.deliver(from, to, usize::MAX);
                }
            }
            let after: Vec<ReceiveCursor> = self.devices.iter().map(|d| d.cursor.clone()).collect();
            if before == after {
                break;
            }
        }
    }
}

type Shown = BTreeMap<String, (Hlc, Option<PinState>)>;

/// What a device shows: each content with its last use and pin, plus everything it keeps.
fn shown(view: &MemoryView) -> (Shown, BTreeSet<String>) {
    let visible = view
        .visible()
        .into_iter()
        .map(|(_, item)| {
            (
                item.reps[0].search_text().into_owned(),
                (item.state.last_used, item.state.pin),
            )
        })
        .collect();
    let stored = view
        .items()
        .into_iter()
        .map(|(_, item)| {
            assert_eq!(item.hidden, !item.state.is_visible(view.watermark()));
            item.reps[0].search_text().into_owned()
        })
        .collect();
    (visible, stored)
}

fn simulate(count: u8, seed: u64) {
    let mut sim = Sim::new(count, seed);
    for _ in 0..STEPS {
        sim.step();
    }
    sim.settle();

    let first = shown(&sim.devices[0].view);
    for (n, other) in sim.devices.iter().enumerate().skip(1) {
        assert_eq!(shown(&other.view), first, "seed {seed}, device {n}");
    }
    for d in &sim.devices {
        assert_eq!(d.view.watermark(), sim.devices[0].view.watermark());
    }
}

#[test]
fn three_devices_converge() {
    for seed in 0..SEEDS {
        simulate(3, seed);
    }
}

#[test]
fn four_devices_converge() {
    for seed in SEEDS..2 * SEEDS {
        simulate(4, seed);
    }
}
