//! Three engines with random copies, pastes, pins, deletes, restores and clears, synced in
//! random pairs while the others are cut off (partitions), then reconnected: once every pair
//! has had a session, all of them show the same history. Engines exchange frames directly.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers fail loudly, like the tests themselves"
)]

mod sync_support;

use std::collections::BTreeSet;

use cy_model::ItemId;
use sync_support::{Device, MINUTE, T0, assert_clean, copied, devices, session, shown};

/// Different contents, so devices often copy the same thing.
const CONTENTS: u64 = 8;
const STEPS: usize = 70;
const SEEDS: u64 = 4;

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

/// A shown item of `device`, and whether it is pinned.
fn pick(device: &Device, rng: &mut Rng) -> Option<(ItemId, bool)> {
    let listed = device.engine.list(None, 0, 10_000);
    if listed.is_empty() {
        return None;
    }
    let chosen = &listed[rng.index(listed.len())];
    Some((chosen.id, chosen.pinned))
}

/// One random step on a random device at `now`.
fn step(devices: &mut [Device], rng: &mut Rng, now: u64) {
    let d = rng.index(devices.len());
    match rng.below(14) {
        0..=4 => {
            let text = format!("demo note {}", rng.below(CONTENTS));
            copied(&mut devices[d].engine, &text, now);
        }
        5 | 6 => {
            if let Some((id, _)) = pick(&devices[d], rng) {
                devices[d].engine.mark_used(id, now).unwrap();
            }
        }
        7 => {
            if let Some((id, _)) = pick(&devices[d], rng) {
                devices[d].engine.delete(id, now).unwrap();
            }
        }
        8 => {
            if let Some((id, pinned)) = pick(&devices[d], rng) {
                devices[d].engine.set_pinned(id, !pinned, now).unwrap();
            }
        }
        9 => {
            let hidden = devices[d].engine.recently_hidden().unwrap();
            if !hidden.is_empty() {
                let id = hidden[rng.index(hidden.len())].summary.id;
                devices[d].engine.restore_hidden(id, now).unwrap();
            }
        }
        10 if rng.below(3) == 0 => {
            devices[d].engine.clear(true, now).unwrap();
        }
        _ => {
            let other = rng.index(devices.len());
            if other != d {
                assert_clean(&session(devices, d, other, now));
            }
        }
    }
}

/// Sessions between every pair until nothing changes, minutes apart so budgets refill.
fn settle(devices: &mut [Device], mut now: u64) {
    for _ in 0..6 {
        now += 5 * MINUTE;
        for a in 0..devices.len() {
            for b in a + 1..devices.len() {
                assert_clean(&session(devices, a, b, now));
            }
        }
    }
}

fn simulate(seed: u64) {
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut devices = devices(3, T0);
    let mut now = T0;
    for _ in 0..STEPS {
        now += 3_000 + rng.below(7_000);
        step(&mut devices, &mut rng, now);
    }
    settle(&mut devices, now);

    let first = shown(&devices[0].engine);
    for (n, device) in devices.iter().enumerate().skip(1) {
        assert_eq!(shown(&device.engine), first, "seed {seed}, device {n}");
    }
    let hidden: Vec<BTreeSet<String>> = devices
        .iter_mut()
        .map(|device| {
            device
                .engine
                .recently_hidden()
                .unwrap()
                .into_iter()
                .map(|item| item.summary.preview)
                .filter(|preview| !first.iter().any(|(shown, _)| shown == preview))
                .collect()
        })
        .collect();
    assert!(hidden.iter().all(|set| set == &hidden[0]), "seed {seed}");
}

#[test]
fn three_devices_converge_after_partitions_and_catch_up() {
    for seed in 0..SEEDS {
        simulate(seed);
    }
}
