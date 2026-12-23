//! Helpers for the sync tests: a group of demo devices, each an engine with its own temporary
//! directory and keystore, and sessions run by handing frames from one engine to the other
//! directly (no network).

#![allow(dead_code, reason = "each test file uses some of the helpers")]

use std::collections::{BTreeSet, VecDeque};

use cy_engine::{Engine, IngestOutcome, Settings, SyncReport};
use cy_link::identity::device_tag;
use cy_link::{DeviceId, Group, Identity, Newcomer, Platform};
use cy_model::{
    ClipEntry, ClipboardSnapshot, Hlc, ItemId, Representation, SecretString, SourceApp,
};
use cy_platform::MemoryKeyStore;
use cy_sync::{Message, OpBody, SignedOp};
use tempfile::TempDir;

/// Start of the tests' time.
pub const T0: u64 = 1_700_000_000_000;
/// One minute.
pub const MINUTE: u64 = 60 * 1000;

/// One demo device.
pub struct Device {
    pub dir: TempDir,
    pub keys: MemoryKeyStore,
    pub engine: Engine,
    pub id: DeviceId,
}

impl Device {
    /// Closes the engine and opens it again from its files.
    pub fn reopen(&mut self, now: u64) {
        // The history allows one open engine at a time: close this one first.
        let (_spare_dir, _spare_keys, spare) = bare_device(now);
        drop(std::mem::replace(&mut self.engine, spare));
        self.engine = Engine::open(self.dir.path(), &self.keys, now).unwrap();
    }

    /// Changes the settings.
    pub fn set(&mut self, change: impl FnOnce(&mut Settings)) {
        let mut settings = self.engine.settings().clone();
        change(&mut settings);
        self.engine.update_settings(settings).unwrap();
    }
}

/// A group of `count` devices: the first founds it and admits the others.
pub fn group(count: u8, now: u64) -> (Group, Vec<Identity>) {
    let (mut group, founder) = Group::found(Platform::current(), "Demo Mac", now).unwrap();
    let mut identities = vec![founder];
    for n in 1..count {
        let identity = Identity::from_seeds(&[n; 32], &[n + 100; 32], group.group_id());
        let newcomer = Newcomer::consenting(
            &identity,
            group.group_id(),
            identities[0].device_id(),
            [n; 32],
            Platform::current(),
        );
        group = group.admit(&identities[0], &newcomer, now).unwrap();
        identities.push(identity);
    }
    (group, identities)
}

/// An engine in a fresh directory, without sync.
pub fn bare_device(now: u64) -> (TempDir, MemoryKeyStore, Engine) {
    let dir = tempfile::tempdir().unwrap();
    let keys = MemoryKeyStore::new();
    let engine = Engine::open(dir.path(), &keys, now).unwrap();
    (dir, keys, engine)
}

/// `count` devices in one group, sync set up and switched on.
pub fn devices(count: u8, now: u64) -> Vec<Device> {
    let (group, identities) = group(count, now);
    identities
        .into_iter()
        .map(|identity| {
            let (dir, keys, mut engine) = bare_device(now);
            let id = identity.device_id();
            engine
                .set_up_sync(&keys, identity, group.clone(), now)
                .unwrap();
            let mut device = Device {
                dir,
                keys,
                engine,
                id,
            };
            device.set(|s| s.sync_enabled = true);
            device
        })
        .collect()
}

/// A plain-text copy at `at`.
pub fn copy(text: &str, at: u64) -> ClipboardSnapshot {
    ClipboardSnapshot {
        entries: vec![ClipEntry::with_data(
            "public.utf8-plain-text",
            text.as_bytes().to_vec(),
        )],
        front_app: Some(SourceApp {
            bundle_id: "com.example.editor".into(),
            name: "Demo Editor".into(),
        }),
        captured_at_ms: at,
    }
}

/// Copies `text` on `engine` at `at`; the id of the item it is now.
pub fn copied(engine: &mut Engine, text: &str, at: u64) -> ItemId {
    match engine.ingest(&copy(text, at)).unwrap().outcome {
        IngestOutcome::Stored { id, .. } | IngestOutcome::Updated { id } => id,
        other => panic!("expected the copy to be kept, got {other:?}"),
    }
}

/// What a device shows: each item's preview and whether it is pinned.
pub fn shown(engine: &Engine) -> BTreeSet<(String, bool)> {
    engine
        .list(None, 0, 10_000)
        .into_iter()
        .map(|s| (s.preview, s.pinned))
        .collect()
}

/// The previews a device shows.
pub fn previews(engine: &Engine) -> BTreeSet<String> {
    shown(engine).into_iter().map(|(text, _)| text).collect()
}

/// Frames waiting for a device: `(to, frame)`.
pub type Queue = VecDeque<(usize, Vec<u8>)>;

/// Opens a session between devices `a` and `b`: both hellos are queued.
pub fn open_session(devices: &mut [Device], a: usize, b: usize) -> Queue {
    let mut queue = Queue::new();
    let (id_a, id_b) = (devices[a].id, devices[b].id);
    for frame in devices[a].engine.sync_hello(id_b).unwrap() {
        queue.push_back((b, frame.to_vec()));
    }
    for frame in devices[b].engine.sync_hello(id_a).unwrap() {
        queue.push_back((a, frame.to_vec()));
    }
    queue
}

/// Delivers everything queued between `a` and `b`, with their replies and their outboxes, until
/// nothing is left; returns every report.
pub fn pump(
    devices: &mut [Device],
    a: usize,
    b: usize,
    queue: &mut Queue,
    now: u64,
) -> Vec<SyncReport> {
    let mut reports = Vec::new();
    loop {
        while let Some((to, frame)) = queue.pop_front() {
            let from = if to == a { b } else { a };
            let peer = devices[from].id;
            let report = devices[to].engine.receive_sync(peer, &frame, now).unwrap();
            for reply in &report.replies {
                queue.push_back((from, reply.to_vec()));
            }
            reports.push(report);
        }
        for (from, to) in [(a, b), (b, a)] {
            let peer = devices[to].id;
            for frame in devices[from].engine.sync_outbox(peer).unwrap() {
                queue.push_back((to, frame.to_vec()));
            }
        }
        if queue.is_empty() {
            return reports;
        }
    }
}

/// A whole session between `a` and `b` at `now`; returns every report.
pub fn session(devices: &mut [Device], a: usize, b: usize, now: u64) -> Vec<SyncReport> {
    let mut queue = open_session(devices, a, b);
    let reports = pump(devices, a, b, &mut queue, now);
    let (id_a, id_b) = (devices[a].id, devices[b].id);
    devices[a].engine.sync_session_closed(id_b);
    devices[b].engine.sync_session_closed(id_a);
    reports
}

/// Asserts that no report of a session asks to close it.
pub fn assert_clean(reports: &[SyncReport]) {
    for report in reports {
        assert!(
            !report.closes_session(),
            "the session closed: {:?} {:?}",
            report.fault,
            report.paused
        );
    }
}

// ---- Hand-made operations of a peer -----------------------------------------------------------

/// The identity of demo device `n` (not the founder) of `device`'s group.
pub fn identity(device: &Device, n: u8) -> Identity {
    let group = device.engine.sync_group().unwrap();
    Identity::from_seeds(&[n; 32], &[n + 100; 32], group.group_id())
}

pub fn text(value: &str) -> Vec<Representation> {
    vec![Representation::PlainText(SecretString::from(value))]
}

pub fn item_id(n: u32) -> ItemId {
    let mut bytes = [0x11; 16];
    bytes[..4].copy_from_slice(&n.to_be_bytes());
    ItemId::from_bytes(bytes)
}

pub fn stamp(author: &Identity, wall_ms: u64) -> Hlc {
    Hlc::new(wall_ms, 0, device_tag(author.device_id()))
}

/// Signs `body` as operation `seq` of `author`, in `device`'s group, as a frame.
pub fn op_frame(device: &Device, author: &Identity, seq: u64, body: OpBody) -> Vec<u8> {
    let group = device.engine.sync_group().unwrap();
    let op = SignedOp::sign(author, group.group_id(), seq, body);
    Message::Op(op).encode().to_vec()
}

pub fn receive(device: &mut Device, peer: DeviceId, frame: &[u8], now: u64) -> SyncReport {
    device.engine.receive_sync(peer, frame, now).unwrap()
}

/// Opens a session from device 1 to device 0 (the hellos are exchanged and answered).
pub fn connected(count: u8) -> Vec<Device> {
    let mut devices = devices(count, T0);
    assert_clean(&session(&mut devices, 0, 1, T0));
    devices
}
