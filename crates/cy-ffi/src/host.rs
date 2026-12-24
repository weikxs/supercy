//! The engine as cy-link's [`SessionHost`]: frames in, replies and outboxes out, and what the
//! shell hears about it.
//!
//! Each peer with a session has a writer task fed through a bounded queue; frames are queued
//! while the engine is locked, so they leave in the order the engine made them. The queue only
//! holds what the engine already decided to send (its own operations and catch-up batches,
//! within its budgets). New operations wait while the queue is full: the engine's outbox is read
//! again once a message left it, so a burst of copies on a slow link only delays them. Replies
//! the peer asked for are different: a peer that does not read what it is sent while asking for
//! more would make the queue grow without bound, so when replies find it full the session is
//! closed instead (the peer catches up from where it is when it connects again).
//!
//! Operations the engine left for later (over a budget, or stamped ahead of this clock) are
//! asked for again when the engine says they can be taken ([`cy_engine::SyncReport`]).

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use cy_engine::{Engine, Frames};
use cy_link::session::{EndReason, PeerSender, SendError, SyncError, TagKeyRing};
use cy_link::{DeviceId, Group, SessionHost};
use cy_platform::{Clock, SystemClock};
use tokio::sync::mpsc;
use zeroize::Zeroizing;

use crate::devices::{device_info, name_of};
use crate::runtime::{SyncHub, lock};

/// Messages (each one or more frames, a catch-up batch at most 8 MiB) queued for one peer before
/// its session is closed.
const WRITER_QUEUE: usize = 16;

/// How often a writer looks for its session's sender before giving up.
const SENDER_TRIES: u32 = 100;
const SENDER_WAIT: Duration = Duration::from_millis(20);

/// The engine and the hub, as the running node sees them. Weak: the node never keeps the engine
/// open after the shell let it go.
pub(crate) struct Host {
    pub(crate) engine: Weak<Mutex<Engine>>,
    pub(crate) hub: Weak<SyncHub>,
}

impl Host {
    fn parts(&self) -> Option<(Arc<Mutex<Engine>>, Arc<SyncHub>)> {
        Some((self.engine.upgrade()?, self.hub.upgrade()?))
    }
}

impl SessionHost for Host {
    fn peer_up(&self, peer: DeviceId) {
        if let Some((engine, hub)) = self.parts() {
            hub.connect_peer(&engine, peer);
        }
    }

    fn peer_down(&self, peer: DeviceId, _reason: EndReason) {
        if let Some((engine, hub)) = self.parts() {
            hub.disconnect_peer(&engine, peer);
        }
    }

    fn frame(&self, peer: DeviceId, frame: Zeroizing<Vec<u8>>) {
        if let Some((engine, hub)) = self.parts()
            && let Some(at_ms) = hub.receive(&engine, peer, &frame)
        {
            hub.schedule_retry(&engine, peer, at_ms);
        }
    }

    fn membership_changed(&self, group: &Group) {
        if let Some((engine, hub)) = self.parts() {
            hub.store_group(&engine, group);
        }
    }

    fn removed(&self, by: &BTreeSet<DeviceId>) {
        if let Some((engine, hub)) = self.parts() {
            let names = {
                let engine = lock(&engine);
                by.iter()
                    .map(|device| name_of(engine.sync_group(), *device))
                    .collect()
            };
            if let Some(observer) = hub.observer() {
                observer.this_device_removed(names);
            }
            hub.state_changed(&engine);
        }
    }

    fn tag_keys_changed(&self, ring: &TagKeyRing) {
        let engine = self.engine.upgrade();
        if let Some(engine) = &engine {
            // A failure keeps the old ring stored; the node still has the new one, and the next
            // rotation or restart stores it again.
            let _ = lock(engine).set_tag_keys(ring.clone());
        }
        let Some(hub) = self.hub.upgrade() else {
            return;
        };
        let had_problem = lock(&hub.key_problem).take().is_some();
        if let Some(engine) = engine.filter(|_| had_problem) {
            hub.state_changed(&engine);
        }
    }

    fn tag_key_rotation_failed(&self, error: SyncError) {
        let Some(hub) = self.hub.upgrade() else {
            return;
        };
        *lock(&hub.key_problem) = Some(error.into());
        if let Some(engine) = self.engine.upgrade() {
            hub.state_changed(&engine);
        }
    }
}

impl SyncHub {
    fn connect_peer(self: &Arc<Self>, engine: &Arc<Mutex<Engine>>, peer: DeviceId) {
        let (queue, frames) = mpsc::channel(WRITER_QUEUE);
        tokio::spawn(write_loop(
            Arc::downgrade(self),
            Arc::downgrade(engine),
            peer,
            frames,
        ));
        let hello = {
            let mut engine = lock(engine);
            let hello = engine.sync_hello(peer);
            if let Ok(hello) = &hello {
                // The queue is new and empty: the hello always fits.
                let _ = queue.try_send(hello.clone());
                lock(&self.writers).insert(peer, queue);
            }
            hello
        };
        if hello.is_err() {
            self.refuse(peer);
            return;
        }
        self.seen(peer, SystemClock.now_ms());
        self.state_changed(engine);
    }

    fn disconnect_peer(&self, engine: &Mutex<Engine>, peer: DeviceId) {
        {
            let mut engine = lock(engine);
            engine.sync_session_closed(peer);
            lock(&self.writers).remove(&peer);
            lock(&self.outbox_waiting).remove(&peer);
            lock(&self.retries).remove(&peer);
        }
        self.seen(peer, SystemClock.now_ms());
        self.state_changed(engine);
    }

    /// One frame from `peer`: the engine merges it, replies and new operations go back. Returns
    /// when to ask the peer again for what the engine left for later, if anything.
    fn receive(&self, engine: &Mutex<Engine>, peer: DeviceId, frame: &[u8]) -> Option<u64> {
        let now = SystemClock.now_ms();
        self.seen(peer, now);
        let (report, to_clipboard, overflowed) = {
            let mut engine = lock(engine);
            let Ok(mut report) = engine.receive_sync(peer, frame, now) else {
                drop(engine);
                self.refuse(peer);
                return None;
            };
            let mut overflowed = false;
            let writer = lock(&self.writers).get(&peer).cloned();
            if let Some(writer) = writer {
                let replies = std::mem::take(&mut report.replies);
                if !replies.is_empty() {
                    overflowed = !enqueue(&writer, replies);
                }
                if !overflowed && !report.closes_session() {
                    self.queue_outbox(&mut engine, peer, &writer);
                }
            }
            (
                report,
                engine.settings().sync_write_to_clipboard,
                overflowed,
            )
        };
        let closes = report.closes_session() || overflowed;
        if closes {
            self.refuse(peer);
        }
        self.tell_received(engine, peer, &report, to_clipboard);
        report.retry_at_ms.filter(|_| !closes)
    }

    /// Tells the shell what a received frame changed.
    fn tell_received(
        &self,
        engine: &Mutex<Engine>,
        peer: DeviceId,
        report: &cy_engine::SyncReport,
        to_clipboard: bool,
    ) {
        let Some(observer) = self.observer() else {
            return;
        };
        if !report.added.is_empty() || !report.changed.is_empty() {
            let added: Vec<String> = report.added.iter().map(ToString::to_string).collect();
            let changed = report.changed.iter().map(ToString::to_string).collect();
            let write = to_clipboard && !added.is_empty();
            observer.items_received(added, changed, write);
        }
        if let Some(reason) = report.paused {
            let device = {
                let engine = lock(engine);
                engine
                    .sync_group()
                    .and_then(|group| device_info(&engine, group, self, peer))
            };
            if let Some(device) = device {
                observer.peer_paused(device, reason.into());
            }
            observer.devices_changed();
        }
    }

    /// Stores `group` and tells the shell about devices that joined (T9).
    pub(crate) fn store_group(&self, engine: &Mutex<Engine>, group: &Group) {
        let joined = {
            let mut engine = lock(engine);
            let before = engine.sync_group().map(Group::members);
            if engine.set_sync_group(group.clone()).is_err() {
                return;
            }
            let me = engine.sync_device();
            let Some(stored) = engine.sync_group() else {
                return;
            };
            let after = stored.members();
            let joined: Vec<DeviceId> = after
                .members
                .keys()
                .chain(after.quarantined.keys())
                .filter(|device| Some(**device) != me)
                .filter(|device| {
                    before.as_ref().is_none_or(|before| {
                        !before.members.contains_key(device)
                            && !before.quarantined.contains_key(device)
                    })
                })
                .copied()
                .collect();
            joined
                .into_iter()
                .filter_map(|device| device_info(&engine, stored, self, device))
                .collect::<Vec<_>>()
        };
        if let Some(observer) = self.observer() {
            for device in joined {
                observer.member_joined(device);
            }
            observer.devices_changed();
        }
    }

    /// Queues the operations each connected peer has not been sent yet. Call with the engine
    /// locked, after a local change.
    pub(crate) fn push_outboxes(&self, engine: &mut Engine) {
        let writers: Vec<_> = lock(&self.writers)
            .iter()
            .map(|(peer, writer)| (*peer, writer.clone()))
            .collect();
        for (peer, writer) in writers {
            self.queue_outbox(engine, peer, &writer);
        }
    }

    /// Queues the operations `peer` has not been sent yet, as one message. Call with the engine
    /// locked. With the writer's queue full they wait: the engine's outbox is read again once a
    /// message left the queue ([`Self::resume_outbox`]), so nothing is lost and the session
    /// stays.
    fn queue_outbox(&self, engine: &mut Engine, peer: DeviceId, writer: &mpsc::Sender<Frames>) {
        // Every producer holds the engine lock, and the writer only takes from the queue: room
        // seen here is still there for the send below.
        if writer.capacity() == 0 {
            lock(&self.outbox_waiting).insert(peer);
            return;
        }
        if let Ok(frames) = engine.sync_outbox(peer)
            && !frames.is_empty()
        {
            let _ = writer.try_send(frames);
        }
    }

    /// After a message left `peer`'s queue: queues the operations that waited for room.
    fn resume_outbox(&self, engine: &Mutex<Engine>, peer: DeviceId) {
        if !lock(&self.outbox_waiting).remove(&peer) {
            return;
        }
        let mut engine = lock(engine);
        let writer = lock(&self.writers).get(&peer).cloned();
        if let Some(writer) = writer {
            self.queue_outbox(&mut engine, peer, &writer);
        }
    }

    /// Asks `peer` again at `at_ms` for what the engine left for later, unless an earlier ask is
    /// due already.
    fn schedule_retry(self: &Arc<Self>, engine: &Arc<Mutex<Engine>>, peer: DeviceId, at_ms: u64) {
        {
            let mut retries = lock(&self.retries);
            if retries.get(&peer).is_some_and(|due| *due <= at_ms) {
                return;
            }
            retries.insert(peer, at_ms);
        }
        let delay = Duration::from_millis(at_ms.saturating_sub(SystemClock.now_ms()));
        let (hub, engine) = (Arc::downgrade(self), Arc::downgrade(engine));
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            if let (Some(hub), Some(engine)) = (hub.upgrade(), engine.upgrade()) {
                hub.retry(&engine, peer, at_ms);
            }
        });
    }

    /// Sends `peer` the catch-up request asked for at `at_ms`, if it is still the one due and
    /// the session is still there.
    fn retry(&self, engine: &Mutex<Engine>, peer: DeviceId, at_ms: u64) {
        {
            let mut retries = lock(&self.retries);
            if retries.get(&peer) != Some(&at_ms) {
                return;
            }
            retries.remove(&peer);
        }
        let mut engine = lock(engine);
        let Some(writer) = lock(&self.writers).get(&peer).cloned() else {
            return;
        };
        if let Ok(frames) = engine.sync_catch_up(peer, SystemClock.now_ms())
            && !frames.is_empty()
            && !enqueue(&writer, frames)
        {
            drop(engine);
            self.refuse(peer);
        }
    }

    /// Closes the session with `peer` (the engine refused it).
    fn refuse(&self, peer: DeviceId) {
        if let Some(node) = self.node() {
            node.close_session(peer);
        }
    }

    /// Tells the shell sync's state now.
    pub(crate) fn state_changed(&self, engine: &Mutex<Engine>) {
        let status = {
            let engine = lock(engine);
            self.status(&engine)
        };
        if let Some(observer) = self.observer() {
            observer.sync_state_changed(status);
            observer.devices_changed();
        }
    }

    /// A sender for the current session with `peer`, waiting a little for a node just started.
    async fn find_sender(self: &Arc<Self>, peer: DeviceId) -> Option<PeerSender> {
        for _ in 0..SENDER_TRIES {
            if let Some(sender) = self.node().and_then(|node| node.sender(peer)) {
                return Some(sender);
            }
            tokio::time::sleep(SENDER_WAIT).await;
        }
        None
    }
}

/// Queues `frames` for the writer; `false` when its queue is full (the peer does not keep up and
/// its session is to be closed). A writer that is gone already counts as done: its session is
/// closing anyway.
fn enqueue(writer: &mpsc::Sender<Frames>, frames: Frames) -> bool {
    !matches!(
        writer.try_send(frames),
        Err(mpsc::error::TrySendError::Full(_))
    )
}

/// Sends the frames queued for `peer`, in order, until the session ends. After each message,
/// the operations that waited for room in the queue are queued.
async fn write_loop(
    hub: Weak<SyncHub>,
    engine: Weak<Mutex<Engine>>,
    peer: DeviceId,
    mut queue: mpsc::Receiver<Frames>,
) {
    let mut sender = None;
    while let Some(frames) = queue.recv().await {
        for frame in frames {
            if !send_one(&hub, peer, &mut sender, frame).await {
                return;
            }
        }
        if let (Some(hub), Some(engine)) = (hub.upgrade(), engine.upgrade()) {
            hub.resume_outbox(&engine, peer);
        }
    }
}

/// Sends `frame`, looking for the session's sender again once when it changed (cy-link replaced
/// the session with a newer one). `false` when there is no session any more.
async fn send_one(
    hub: &Weak<SyncHub>,
    peer: DeviceId,
    sender: &mut Option<PeerSender>,
    frame: Zeroizing<Vec<u8>>,
) -> bool {
    for _ in 0..2 {
        if sender.is_none() {
            let Some(hub) = hub.upgrade() else {
                return false;
            };
            *sender = hub.find_sender(peer).await;
        }
        let Some(current) = sender.as_ref() else {
            return false;
        };
        match current.send(frame.clone()).await {
            Ok(()) => return true,
            // A frame over the limit is a bug in the engine. It counts as sent there, so the
            // session closes rather than go on without it: the peer catches up from where it is
            // when it connects again.
            Err(SendError::TooLarge) => {
                if let Some(hub) = hub.upgrade() {
                    hub.refuse(peer);
                }
                return false;
            }
            Err(SendError::Full | SendError::Closed) => *sender = None,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames() -> Frames {
        vec![Zeroizing::new(vec![1, 2, 3])]
    }

    #[test]
    fn a_full_writer_queue_asks_to_close_the_session() {
        let (writer, mut queue) = mpsc::channel(WRITER_QUEUE);

        for n in 0..WRITER_QUEUE {
            assert!(enqueue(&writer, frames()), "message {n}");
        }

        assert!(!enqueue(&writer, frames()));
        assert!(queue.try_recv().is_ok());
        assert!(enqueue(&writer, frames()));
    }

    #[test]
    fn a_failed_rotation_is_kept_for_the_shell_until_a_new_key_arrives() {
        let hub = Arc::new(SyncHub::default());
        let host = Host {
            engine: Weak::new(),
            hub: Arc::downgrade(&hub),
        };
        let (group, _) = Group::found(cy_link::Platform::Linux, "Demo-PC", 60_000).unwrap();

        host.tag_key_rotation_failed(SyncError::Exhausted);
        assert_eq!(
            *lock(&hub.key_problem),
            Some(crate::SyncKeyProblem::Exhausted)
        );
        host.tag_key_rotation_failed(SyncError::Random);
        assert_eq!(*lock(&hub.key_problem), Some(crate::SyncKeyProblem::Failed));
        host.tag_keys_changed(&TagKeyRing::from_group(&group, 60_000));
        assert_eq!(*lock(&hub.key_problem), None);
    }

    #[test]
    fn new_operations_wait_for_room_instead_of_closing_the_session() {
        let hub = SyncHub::default();
        let dir = tempfile::tempdir().unwrap();
        let keys = cy_platform::MemoryKeyStore::new();
        let engine = Mutex::new(Engine::open(dir.path(), &keys, 60_000).unwrap());
        let peer = DeviceId([7; 32]);
        let (writer, mut queue) = mpsc::channel(WRITER_QUEUE);
        lock(&hub.writers).insert(peer, writer.clone());
        for n in 0..WRITER_QUEUE {
            assert!(enqueue(&writer, frames()), "message {n}");
        }

        hub.queue_outbox(&mut lock(&engine), peer, &writer);

        assert!(lock(&hub.outbox_waiting).contains(&peer), "waits for room");
        assert!(queue.try_recv().is_ok());
        hub.resume_outbox(&engine, peer);
        assert!(!lock(&hub.outbox_waiting).contains(&peer), "read again");
    }

    #[test]
    fn a_writer_that_is_gone_is_not_an_overflow() {
        let (writer, queue) = mpsc::channel(1);
        drop(queue);

        assert!(enqueue(&writer, frames()));
    }
}
