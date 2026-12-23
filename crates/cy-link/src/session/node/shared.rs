//! The state a running sync service shares between its tasks, and the changes to the group and the tag keys
//! that sessions bring.
//!
//! The lock is never held across an `await`: every method takes what it needs, lets go, then talks to
//! sessions and the host.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::{Notify, mpsc};
use tokio::task::{AbortHandle, JoinSet};
use zeroize::Zeroizing;

use super::supervisor::Command;
use crate::flow::pair_open::WallClock;
use crate::group::Group;
use crate::identity::{DeviceId, Identity};
use crate::lan::interfaces::{Eligible, peer_is_on_link};
use crate::membership::{Member, MemberEvent, Membership};
use crate::session::advert::{from_txt, recognise};
use crate::session::directory::FoundPeer;
use crate::session::frame::RecordKind;
use crate::session::gate::{
    Candidate, HandshakeGate, MAX_ANNOUNCED_ADDRESSES, PeerBook, Permit, SessionRank,
};
use crate::session::handshake::{HandshakeParams, ReplayCache};
use crate::session::host::{Delivery, EndReason};
use crate::session::network::on_approved_network;
use crate::session::rekey::RekeyEnvelope;
use crate::session::slot::Slot;
use crate::session::tag_keys::TagKeyRing;
use crate::session::{Jitter, SessionTimers};

mod changes;

/// What a session's sending loop is asked to do.
pub(crate) enum Control {
    /// Send a control record.
    Send(RecordKind, Zeroizing<Vec<u8>>),
    /// End the session.
    Close(EndReason),
    /// A control record arrived.
    Received(RecordKind, Zeroizing<Vec<u8>>),
    /// The receiving loop stopped.
    ReaderEnded(EndReason),
}

/// What a session with a peer may carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SessionKind {
    /// Both devices are members: membership events, tag keys and application data.
    Full,
    /// One of the two waits in quarantine: membership events only, so that it learns when a member
    /// confirms it (or removes it). It is given no tag key and no application data, and the host does not
    /// hear of the session.
    MembersOnly,
}

/// What a session between `me` and `peer` may carry under `members`; `None` when there may be none.
pub(crate) fn session_kind(
    members: &Membership,
    me: DeviceId,
    peer: DeviceId,
) -> Option<SessionKind> {
    if peer == me {
        return None;
    }
    match (members.is_member(me), members.is_member(peer)) {
        (true, true) => Some(SessionKind::Full),
        (true, false) if members.is_quarantined(peer) => Some(SessionKind::MembersOnly),
        (false, true) if members.is_quarantined(me) => Some(SessionKind::MembersOnly),
        _ => None,
    }
}

/// The devices `me` may have a session with under `members`.
pub(crate) fn session_peers(members: &Membership, me: DeviceId) -> BTreeMap<DeviceId, Member> {
    members
        .members
        .iter()
        .chain(&members.quarantined)
        .filter(|(device, _)| session_kind(members, me, **device).is_some())
        .map(|(device, member)| (*device, member.clone()))
        .collect()
}

/// Whether `device` is in the group: a member, or quarantined until a member confirms it.
pub(crate) fn is_in_group(members: &Membership, device: DeviceId) -> bool {
    members.is_member(device) || members.is_quarantined(device)
}

/// A registered session.
#[derive(Clone)]
pub(crate) struct SessionEntry {
    pub(crate) id: u64,
    pub(crate) rank: SessionRank,
    /// What it may carry; set when it is registered.
    pub(crate) kind: SessionKind,
    /// The session's local address; it closes when that address leaves the approved networks.
    pub(crate) local: Option<IpAddr>,
    pub(crate) data: mpsc::Sender<Zeroizing<Vec<u8>>>,
    pub(crate) control: mpsc::Sender<Control>,
    pub(crate) kill: Arc<Notify>,
}

impl SessionEntry {
    /// Queues `control`; a session too busy to take it is ended.
    pub(crate) fn post(&self, control: Control) {
        if self.control.try_send(control).is_err() {
            self.kill.notify_one();
        }
    }

    pub(crate) fn close(&self, reason: EndReason) {
        self.post(Control::Close(reason));
    }
}

/// What registering a session decided.
pub(crate) enum Registered {
    /// The first session with the peer, carrying this.
    First(SessionKind),
    /// It replaced this one, which must close; it carries this.
    Replaced(SessionEntry, SessionKind),
    /// Another session with the peer is kept; this one must close.
    Lost,
    /// Sync stopped or this device left the group.
    Refused,
    /// There may be no session with the peer: it is not in the group, or neither of the two is a member.
    NotAMember,
}

struct State {
    group: Group,
    ring: TagKeyRing,
    sessions: BTreeMap<DeviceId, SessionEntry>,
    responder: Option<HandshakeParams>,
    local_addrs: Vec<Eligible>,
    port: Option<u16>,
    gate: HandshakeGate,
    book: PeerBook,
    stopped: bool,
    /// This device left the group: it is neither a member nor quarantined. A quarantined device is not
    /// removed: it keeps sessions with the members for their membership events, to learn of its confirmation.
    removed: bool,
    /// Counts the changes of `group`, to order the snapshots handed to the host.
    group_version: u64,
    /// Counts the changes of `ring`, likewise.
    ring_version: u64,
}

pub(crate) struct Shared {
    pub(crate) identity: Arc<Identity>,
    pub(crate) me: DeviceId,
    pub(crate) timers: SessionTimers,
    pub(crate) jitter: Jitter,
    pub(crate) replay: Mutex<ReplayCache>,
    clock: WallClock,
    host: mpsc::Sender<Delivery>,
    commands: mpsc::Sender<Command>,
    state: Mutex<State>,
    tasks: Mutex<JoinSet<()>>,
    next_id: AtomicU64,
    listening: AtomicBool,
}

/// Parts of a new [`Shared`].
pub(crate) struct Parts {
    pub(crate) identity: Arc<Identity>,
    pub(crate) group: Group,
    pub(crate) ring: TagKeyRing,
    pub(crate) clock: WallClock,
    pub(crate) timers: SessionTimers,
    pub(crate) jitter: Jitter,
    pub(crate) host: mpsc::Sender<Delivery>,
    pub(crate) commands: mpsc::Sender<Command>,
}

/// The current members other than this device with their static keys, and the registration.
pub(crate) type ResponderView = (Vec<(DeviceId, [u8; 32])>, HandshakeParams);

pub(crate) fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

impl Shared {
    pub(crate) fn new(parts: Parts) -> Self {
        let now = (parts.clock)();
        Self {
            me: parts.identity.device_id(),
            identity: parts.identity,
            timers: parts.timers,
            jitter: parts.jitter,
            replay: Mutex::new(ReplayCache::default()),
            clock: parts.clock,
            host: parts.host,
            commands: parts.commands,
            state: Mutex::new(State {
                group: parts.group,
                ring: parts.ring,
                sessions: BTreeMap::new(),
                responder: None,
                local_addrs: Vec::new(),
                port: None,
                gate: HandshakeGate::new(now),
                book: PeerBook::default(),
                stopped: false,
                removed: false,
                group_version: 0,
                ring_version: 0,
            }),
            tasks: Mutex::new(JoinSet::new()),
            next_id: AtomicU64::new(1),
            listening: AtomicBool::new(false),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn now(&self) -> u64 {
        (self.clock)()
    }

    pub(crate) fn next_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    /// Runs `task` until it ends or sync stops.
    pub(crate) fn spawn<F>(&self, task: F) -> AbortHandle
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let mut tasks = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);
        while tasks.try_join_next().is_some() {}
        tasks.spawn(task)
    }

    /// Waits up to `linger` for every task, then ends the rest.
    pub(crate) async fn finish_tasks(&self, linger: Duration) {
        let mut tasks =
            std::mem::take(&mut *self.tasks.lock().unwrap_or_else(PoisonError::into_inner));
        let _ = tokio::time::timeout(linger, async { while tasks.join_next().await.is_some() {} })
            .await;
        tasks.abort_all();
    }

    /// Ends every task at once.
    pub(crate) fn abort_tasks(&self) {
        self.tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .abort_all();
    }

    /// Hands `item` to the host; `false` when the host is gone.
    pub(crate) async fn deliver(&self, item: Delivery) -> bool {
        self.host.send(item).await.is_ok()
    }

    pub(crate) fn request(&self, command: Command) {
        let _ = self.commands.try_send(command);
    }

    pub(crate) async fn command(&self, command: Command) {
        let _ = self.commands.send(command).await;
    }

    pub(crate) fn is_listening(&self) -> bool {
        self.listening.load(Ordering::SeqCst)
    }

    /// Whether this device may sync: not stopped and still in the group (a member, or quarantined).
    pub(crate) fn is_active(&self) -> bool {
        let state = self.lock();
        !state.stopped && !state.removed
    }

    pub(crate) fn group(&self) -> Group {
        self.lock().group.clone()
    }

    pub(crate) fn ring(&self) -> TagKeyRing {
        self.lock().ring.clone()
    }

    pub(crate) fn port(&self) -> Option<u16> {
        self.lock().port
    }

    /// The peers with a session, whatever it carries.
    #[cfg(test)]
    pub(crate) fn peers(&self) -> Vec<DeviceId> {
        self.lock().sessions.keys().copied().collect()
    }

    /// The peers with a session that carries application data.
    pub(crate) fn data_peers(&self) -> Vec<DeviceId> {
        self.lock()
            .sessions
            .iter()
            .filter(|(_, entry)| entry.kind == SessionKind::Full)
            .map(|(peer, _)| *peer)
            .collect()
    }

    /// The queue of application frames for `peer`; `None` without a session that carries them.
    pub(crate) fn data_sender(&self, peer: DeviceId) -> Option<mpsc::Sender<Zeroizing<Vec<u8>>>> {
        self.lock()
            .sessions
            .get(&peer)
            .filter(|entry| entry.kind == SessionKind::Full)
            .map(|entry| entry.data.clone())
    }

    pub(crate) fn current_key(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(*self.lock().ring.current_key())
    }

    /// The registration responders use, the addresses it listens on and its port; all `None` when not
    /// listening.
    pub(crate) fn set_registration(
        &self,
        responder: Option<HandshakeParams>,
        local_addrs: Vec<Eligible>,
        port: Option<u16>,
    ) {
        let mut state = self.lock();
        self.listening.store(responder.is_some(), Ordering::SeqCst);
        state.responder = responder;
        state.local_addrs = local_addrs;
        state.port = port;
    }

    /// The devices this device may have a session with, with their static keys, and the registration, for
    /// a responder; `None` when not listening or not active.
    pub(crate) fn responder_view(&self) -> Option<ResponderView> {
        let state = self.lock();
        if state.stopped || state.removed {
            return None;
        }
        let params = state.responder?;
        let members = session_peers(&state.group.members(), self.me)
            .into_values()
            .map(|m| (m.device, m.dx_public))
            .collect();
        Some((members, params))
    }

    /// The static key of `device` when this device may have a session with it.
    pub(crate) fn member_dx(&self, device: DeviceId) -> Option<[u8; 32]> {
        session_peers(&self.lock().group.members(), self.me)
            .get(&device)
            .map(|m| m.dx_public)
    }

    pub(crate) fn gate_begin(&self, addr: IpAddr) -> Option<Permit> {
        let now = self.now();
        let mut guard = self.lock();
        let state = &mut *guard;
        let known = state.book.is_member_address(addr);
        state.gate.begin(known, now)
    }

    pub(crate) fn gate_end(&self, permit: Permit) {
        self.lock().gate.end(permit);
    }

    pub(crate) fn member_seen_at(&self, device: DeviceId, addr: IpAddr) {
        self.lock().book.member_seen_at(device, addr);
    }

    pub(crate) fn attempt_failed(&self, device: DeviceId) {
        let now = self.now();
        let (min, max) = (millis(self.timers.retry_min), millis(self.timers.retry_max));
        self.lock().book.failed(device, now, min, max);
    }

    pub(crate) fn attempt_connected(&self, device: DeviceId) {
        self.lock().book.connected(device);
    }

    /// Registers a session that finished its start; of two with one peer, both devices keep the same. The
    /// peer's membership is checked under the same lock, so a removal taken since the start cannot leave a
    /// removed peer registered (and given the next tag key).
    pub(crate) fn register(&self, peer: DeviceId, entry: SessionEntry) -> Registered {
        let mut state = self.lock();
        if state.stopped || state.removed {
            return Registered::Refused;
        }
        let Some(kind) = session_kind(&state.group.members(), self.me, peer) else {
            return Registered::NotAMember;
        };
        let entry = SessionEntry { kind, ..entry };
        let existing = state.sessions.get(&peer).map(|e| e.rank);
        match existing {
            Some(rank) if rank <= entry.rank => Registered::Lost,
            _ => match state.sessions.insert(peer, entry) {
                Some(previous) => Registered::Replaced(previous, kind),
                None => Registered::First(kind),
            },
        }
    }

    /// Removes the session `id` with `peer`; `false` when another session took its place.
    pub(crate) fn unregister(&self, peer: DeviceId, id: u64) -> bool {
        let now = self.now();
        let mut state = self.lock();
        if state.sessions.get(&peer).is_none_or(|entry| entry.id != id) {
            return false;
        }
        state.sessions.remove(&peer);
        state.book.ended(peer, now);
        true
    }

    /// Asks the session with `peer`, if any, to close because the host refused it.
    pub(crate) fn close_peer(&self, peer: DeviceId) {
        let entry = self.lock().sessions.get(&peer).cloned();
        if let Some(entry) = entry {
            entry.close(EndReason::Refused);
        }
    }

    /// Marks sync stopped and asks every session to close.
    pub(crate) fn stop_sessions(&self) {
        let entries: Vec<SessionEntry> = {
            let mut state = self.lock();
            state.stopped = true;
            state.sessions.values().cloned().collect()
        };
        for entry in entries {
            entry.close(EndReason::Stopped);
        }
    }

    /// The membership events, for a session start.
    pub(crate) fn events(&self) -> Vec<MemberEvent> {
        self.lock().group.events().to_vec()
    }

    /// The tag key envelopes to give `peer`, checked under the same lock: every accepted one when both are
    /// current members, none when one of them is quarantined, and `None` when there may be no session.
    pub(crate) fn envelopes_for(&self, peer: DeviceId) -> Option<Vec<RekeyEnvelope>> {
        let now = self.now();
        let state = self.lock();
        match session_kind(&state.group.members(), self.me, peer)? {
            SessionKind::Full => Some(state.ring.envelopes(now)),
            SessionKind::MembersOnly => Some(Vec::new()),
        }
    }

    /// Records announcements other than this device's own. One from a device this one may have a session
    /// with (by its hint: a current member, or a quarantined device when this one is a member), on the
    /// link of an address this device listens on, from an address that did not show another member in the
    /// same slot, becomes a candidate to connect to. A stranger's announcement changes nothing, and only the
    /// first [`MAX_ANNOUNCED_ADDRESSES`] addresses of an announcement are looked at.
    pub(crate) fn found(&self, peers: Vec<FoundPeer>) {
        let now = self.now();
        let slot = Slot::at(now);
        let mut guard = self.lock();
        let state = &mut *guard;
        if state.stopped || state.removed || state.local_addrs.is_empty() {
            return;
        }
        let members = state.group.members();
        let reachable = session_peers(&members, self.me);
        let members = Membership {
            members: reachable,
            ..members
        };
        let keys = state.ring.accepted_keys(now);
        for peer in peers {
            let Ok(advert) = from_txt(&peer.txt) else {
                continue;
            };
            if state
                .responder
                .is_some_and(|ours| ours.nonce == advert.nonce)
            {
                continue;
            }
            let Some((device, hint_slot)) = recognise(&advert, &members, self.me, &keys, slot)
            else {
                continue;
            };
            let local = &state.local_addrs;
            let book = &mut state.book;
            let addrs: Vec<(IpAddr, Option<u32>)> = peer
                .addrs
                .into_iter()
                .take(MAX_ANNOUNCED_ADDRESSES)
                .filter(|(addr, scope)| local.iter().any(|e| peer_is_on_link(e, *addr, *scope)))
                .filter(|(addr, _)| book.admit_address(*addr, device, advert.hint, hint_slot, now))
                .collect();
            if addrs.is_empty() {
                continue;
            }
            let params = HandshakeParams {
                versions: advert.versions,
                slot: hint_slot,
                nonce: advert.nonce,
            };
            book.found(device, addrs, peer.port, params, now);
        }
    }

    /// Asks every session whose local address is not one of `approved` to close: the network it runs on was
    /// forgotten, changed or is no longer approved (such as one that turned public).
    pub(crate) fn close_off_network(&self, approved: &[Eligible]) {
        let entries: Vec<SessionEntry> = self
            .lock()
            .sessions
            .values()
            .filter(|entry| !on_approved_network(entry.local, approved))
            .cloned()
            .collect();
        for entry in entries {
            entry.close(EndReason::Stopped);
        }
    }

    /// The candidates to connect to now.
    pub(crate) fn due(&self) -> Vec<Candidate> {
        let now = self.now();
        let fallback = millis(self.timers.role_fallback);
        let mut guard = self.lock();
        let state = &mut *guard;
        if state.stopped || state.removed || state.local_addrs.is_empty() {
            return Vec::new();
        }
        let members: BTreeSet<DeviceId> = session_peers(&state.group.members(), self.me)
            .into_keys()
            .collect();
        let connected: BTreeSet<DeviceId> = state.sessions.keys().copied().collect();
        state.book.keep_members(&members);
        state.book.forget_stale(Slot::at(now));
        state.book.due(self.me, &members, &connected, now, fallback)
    }
}
