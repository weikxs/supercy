//! Whole sync services on loopback with the in-memory directory and short timers.

use std::collections::BTreeSet;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;
use tokio::time::Instant;
use zeroize::Zeroizing;

use super::{SyncConfig, SyncNode};
use crate::group::Group;
use crate::identity::{DeviceId, Identity};
use crate::membership::MemberEvent;
use crate::membership::codec::event_to_value;
use crate::session::advert::{SyncAdvert, VersionRange, device_hint, from_txt, recognise, to_txt};
use crate::session::directory::{FoundPeer, MEMORY_INTERFACE, SyncDirectory, SyncDiscovery};
use crate::session::frame::MAX_BODY;
use crate::session::handshake::{HandshakeError, HandshakeParams, initiate};
use crate::session::host::{EndReason, SendError, SessionHost};
use crate::session::network::{ApprovedNetworks, NetworkKey, NetworkObservation};
use crate::session::slot::{SLOT_MS, Slot};
use crate::session::tag_keys::TagKeyRing;
use crate::session::testing::{NOW_MS, admitted, founded, two_members};
use crate::session::{JITTER_MAX, SessionTimers, SyncError, no_jitter, random_jitter};
use crate::transport::Route;
use crate::transport::tests::refused_within;

const WAIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Seen {
    Up(DeviceId),
    Down(DeviceId, EndReason),
    Frame(DeviceId, Vec<u8>),
    Members(usize),
    Removed(BTreeSet<DeviceId>),
    Keys(u32),
    RotationFailed(SyncError),
}

/// A host that records what it is told.
#[derive(Default)]
struct Recorder(Mutex<Vec<Seen>>);

impl Recorder {
    fn push(&self, seen: Seen) {
        self.0.lock().unwrap().push(seen);
    }

    fn seen(&self) -> Vec<Seen> {
        self.0.lock().unwrap().clone()
    }

    async fn wait_for(&self, what: &str, test: impl Fn(&[Seen]) -> bool) {
        let deadline = Instant::now() + WAIT;
        while !test(&self.seen()) {
            assert!(
                Instant::now() < deadline,
                "waited for {what}: {:?}",
                self.seen()
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

impl SessionHost for Recorder {
    fn peer_up(&self, peer: DeviceId) {
        self.push(Seen::Up(peer));
    }

    fn peer_down(&self, peer: DeviceId, reason: EndReason) {
        self.push(Seen::Down(peer, reason));
    }

    fn frame(&self, peer: DeviceId, frame: Zeroizing<Vec<u8>>) {
        self.push(Seen::Frame(peer, frame.to_vec()));
    }

    fn membership_changed(&self, group: &Group) {
        self.push(Seen::Members(group.events().len()));
    }

    fn removed(&self, by: &BTreeSet<DeviceId>) {
        self.push(Seen::Removed(by.clone()));
    }

    fn tag_keys_changed(&self, ring: &TagKeyRing) {
        self.push(Seen::Keys(ring.current_epoch()));
    }

    fn tag_key_rotation_failed(&self, error: SyncError) {
        self.push(Seen::RotationFailed(error));
    }
}

async fn wait_until(what: &str, test: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !test() {
        assert!(Instant::now() < deadline, "waited for {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn quick() -> SessionTimers {
    SessionTimers {
        handshake: Duration::from_secs(2),
        start: Duration::from_secs(5),
        heartbeat: Duration::from_millis(100),
        idle: Duration::from_secs(2),
        role_fallback: Duration::from_millis(300),
        rehandshake: Duration::from_hours(1),
        rehandshake_bytes: u64::MAX,
        tick: Duration::from_millis(20),
        browse_poll: Duration::from_millis(20),
        retry_min: Duration::from_millis(50),
        retry_max: Duration::from_millis(200),
    }
}

/// The loopback card's network, its id under the test key, and that network approved.
fn network() -> (NetworkKey, NetworkObservation, ApprovedNetworks) {
    let key = NetworkKey::from_bytes(&[3; 32]);
    let seen = NetworkObservation {
        interface: MEMORY_INTERFACE.to_owned(),
        ssid: Some(b"Demo-Net".to_vec()),
        gateway_mac: Some([2, 0, 0, 0, 0, 1]),
    };
    let approved = ApprovedNetworks::new().approving(key.identify(&seen).unwrap());
    (key, seen, approved)
}

fn config(
    identity: Identity,
    group: &Group,
    directory: &SyncDirectory,
    clock: &Arc<AtomicU64>,
    timers: SessionTimers,
) -> SyncConfig {
    let (key, seen, approved) = network();
    let ring = TagKeyRing::from_group(group, NOW_MS);
    let mut config = SyncConfig::new(
        Arc::new(identity),
        group.clone(),
        ring,
        key,
        SyncDiscovery::Memory(directory.clone()),
    );
    let time = Arc::clone(clock);
    config.approved = approved;
    config.networks = vec![seen];
    config.timers = timers;
    config.clock = Arc::new(move || time.load(Ordering::SeqCst));
    config.jitter = no_jitter();
    config
}

struct Device {
    node: SyncNode,
    host: Arc<Recorder>,
    id: DeviceId,
}

async fn start_with(
    identity: Identity,
    group: &Group,
    directory: &SyncDirectory,
    clock: &Arc<AtomicU64>,
    timers: SessionTimers,
) -> Device {
    let id = identity.device_id();
    let host = Arc::new(Recorder::default());
    let node = SyncNode::start(
        config(identity, group, directory, clock, timers),
        host.clone(),
    )
    .await
    .unwrap();
    Device { node, host, id }
}

async fn start(
    identity: Identity,
    group: &Group,
    directory: &SyncDirectory,
    clock: &Arc<AtomicU64>,
) -> Device {
    start_with(identity, group, directory, clock, quick()).await
}

fn clock() -> Arc<AtomicU64> {
    Arc::new(AtomicU64::new(NOW_MS))
}

/// The same keys again, for signing while the original runs in a node.
fn twin(identity: &Identity, group: &Group) -> Identity {
    Identity::from_secret_bytes(&identity.secret_bytes()[..], group.group_id()).unwrap()
}

fn is_up(peer: DeviceId) -> impl Fn(&[Seen]) -> bool {
    move |seen| seen.contains(&Seen::Up(peer))
}

fn listed_advert(
    directory: &SyncDirectory,
    pick: impl Fn(&SyncAdvert) -> bool,
) -> Option<SyncAdvert> {
    directory
        .listed()
        .iter()
        .filter_map(|found| from_txt(&found.txt).ok())
        .find(pick)
}

#[tokio::test]
async fn two_members_find_each_other_and_exchange_frames() {
    let (group, founder, member) = two_members();
    let (directory, clock) = (SyncDirectory::default(), clock());
    let mut a = start(founder, &group, &directory, &clock).await;
    let mut b = start(member, &group, &directory, &clock).await;

    a.host.wait_for("a session", is_up(b.id)).await;
    b.host.wait_for("a session", is_up(a.id)).await;
    let hello = b"Hello from Supercy".to_vec();
    let demo = "示例文本".as_bytes().to_vec();
    a.node
        .sender(b.id)
        .unwrap()
        .send(Zeroizing::new(hello.clone()))
        .await
        .unwrap();
    b.node
        .sender(a.id)
        .unwrap()
        .try_send(Zeroizing::new(demo.clone()))
        .unwrap();

    b.host
        .wait_for("a frame", |s| s.contains(&Seen::Frame(a.id, hello.clone())))
        .await;
    a.host
        .wait_for("a frame", |s| s.contains(&Seen::Frame(b.id, demo.clone())))
        .await;
    assert_eq!(a.node.peers(), vec![b.id]);
    let sender = a.node.sender(b.id).unwrap();
    assert_eq!(sender.peer(), b.id);
    assert_eq!(
        sender.try_send(Zeroizing::new(vec![0; MAX_BODY + 1])),
        Err(SendError::TooLarge)
    );
    a.node.stop().await;
    b.host
        .wait_for("the end", |s| {
            s.iter()
                .any(|seen| matches!(seen, Seen::Down(peer, _) if *peer == a.id))
        })
        .await;
    assert_eq!(
        sender.send(Zeroizing::new(hello)).await,
        Err(SendError::Closed)
    );
    b.node.stop().await;
}

#[tokio::test]
async fn a_stranger_is_refused_before_any_callback() {
    let (group, founder) = founded();
    let (_, stranger) = founded();
    let (founder_id, founder_dx) = (founder.device_id(), founder.dx_public());
    let (directory, clock) = (SyncDirectory::default(), clock());
    let a = start(founder, &group, &directory, &clock).await;
    let found: FoundPeer = directory.listed().remove(0);
    let advert = from_txt(&found.txt).unwrap();
    let params = HandshakeParams {
        versions: advert.versions,
        slot: Slot::at(NOW_MS),
        nonce: advert.nonce,
    };

    let mut stream = TcpStream::connect(("127.0.0.1", found.port)).await.unwrap();
    let result = initiate(
        &mut stream,
        stranger.exchange_secret(),
        founder_id,
        &founder_dx,
        &params,
    )
    .await;

    assert!(matches!(result, Err(HandshakeError::Refused)));
    let mut rest = Vec::new();
    let _ = stream.read_to_end(&mut rest).await;
    assert!(rest.is_empty(), "the connection was closed");
    assert!(a.host.seen().is_empty());
}

#[tokio::test]
async fn stopping_leaves_no_listener_and_no_announcement() {
    let (group, founder) = founded();
    let (directory, clock) = (SyncDirectory::default(), clock());
    let mut a = start(founder, &group, &directory, &clock).await;
    let port = a.node.port().unwrap();
    assert!(a.node.is_listening());
    assert_eq!(directory.listed().len(), 1);

    a.node.stop().await;

    assert!(!a.node.is_listening());
    assert_eq!(a.node.port(), None);
    assert!(directory.listed().is_empty());
    let route = Route::Lan {
        addrs: vec![(IpAddr::from([127, 0, 0, 1]), None)],
        port,
    };
    assert!(refused_within(&route, WAIT).await);
}

#[tokio::test]
async fn sync_listens_only_on_approved_networks() {
    let (group, founder) = founded();
    let (_, stranger) = founded();
    let (directory, clock) = (SyncDirectory::default(), clock());
    let mut unapproved = config(founder, &group, &directory, &clock, quick());
    unapproved.approved = ApprovedNetworks::new();
    let mut node = SyncNode::start(unapproved, Arc::new(Recorder::default()))
        .await
        .unwrap();
    assert!(!node.is_listening());
    assert!(directory.listed().is_empty());

    let (_, seen, approved) = network();
    node.set_networks(vec![seen], approved).await;
    wait_until("listening", || node.is_listening()).await;
    assert_eq!(directory.listed().len(), 1);
    node.set_networks(Vec::new(), ApprovedNetworks::new()).await;
    wait_until("silence", || !node.is_listening()).await;
    assert!(directory.listed().is_empty());
    node.stop().await;

    let refused = SyncNode::start(
        config(stranger, &group, &directory, &clock, quick()),
        Arc::new(Recorder::default()),
    )
    .await;
    assert!(matches!(refused, Err(SyncError::NotAMember)));
    let (_, someone) = founded();
    let defaults = SyncConfig::new(
        Arc::new(someone),
        group.clone(),
        TagKeyRing::from_group(&group, NOW_MS),
        NetworkKey::from_bytes(&[1; 32]),
        SyncDiscovery::System,
    );
    assert!((defaults.clock)() > NOW_MS);
    assert_eq!(defaults.timers, SessionTimers::default());
}

#[tokio::test]
async fn a_removal_closes_the_session_tells_the_removed_device_and_rotates_the_key() {
    let (group, founder, member) = two_members();
    let signer = twin(&founder, &group);
    let (directory, clock) = (SyncDirectory::default(), clock());
    let mut a = start(founder, &group, &directory, &clock).await;
    let mut b = start(member, &group, &directory, &clock).await;
    a.host.wait_for("a session", is_up(b.id)).await;

    let removed = group.remove(&signer, b.id, NOW_MS).unwrap();
    a.node.update_group(&removed).await;

    let by_a: BTreeSet<DeviceId> = [a.id].into();
    b.host
        .wait_for("its removal", |s| s.contains(&Seen::Removed(by_a.clone())))
        .await;
    a.host
        .wait_for("the end", |s| {
            s.contains(&Seen::Down(b.id, EndReason::NotAMember))
        })
        .await;
    a.host
        .wait_for("a new key", |s| s.contains(&Seen::Keys(1)))
        .await;
    wait_until("the removed device stops", || !b.node.is_listening()).await;
    assert_eq!(b.node.tag_keys().current_epoch(), 0);
    let key = *a.node.tag_keys().current_key();
    let ours = |advert: &SyncAdvert| device_hint(&key, a.id, Slot(0), &advert.nonce) == advert.hint;
    wait_until("the announcement under the new key", || {
        listed_advert(&directory, ours).is_some()
    })
    .await;
    let advert = listed_advert(&directory, ours).unwrap();
    let theirs = b.node.tag_keys();

    assert_eq!(
        recognise(
            &advert,
            &b.node.group().members(),
            b.id,
            &theirs.accepted_keys(NOW_MS),
            Slot(0)
        ),
        None
    );
    a.node.stop().await;
    b.node.stop().await;
}

/// `group` as stored with `extra` added, whether it counts or not.
fn stored_with(group: &Group, extra: &MemberEvent) -> Group {
    use ciborium::Value;
    /// The key of the events in a stored group.
    const EVENTS: u64 = 4;
    let mut value: Value = ciborium::de::from_reader(&group.to_bytes()[..]).unwrap();
    let events = match &mut value {
        Value::Map(pairs) => pairs
            .iter_mut()
            .find(|(key, _)| *key == Value::Integer(EVENTS.into()))
            .map(|(_, events)| events),
        _ => None,
    };
    let Some(Value::Array(events)) = events else {
        panic!("a stored group has events");
    };
    events.push(event_to_value(extra));
    let mut bytes = Vec::new();
    ciborium::ser::into_writer(&value, &mut bytes).unwrap();
    Group::from_bytes(&bytes).unwrap()
}

#[tokio::test]
async fn a_session_start_that_reveals_a_removal_closes_before_any_data() {
    let (base, founder) = founded();
    let (with_a, a_identity) = admitted(&base, &founder);
    let (with_b, b_identity) = admitted(&with_a, &founder);
    let (with_c, c_identity) = admitted(&with_b, &a_identity);
    let full = with_c
        .remove(&c_identity, b_identity.device_id(), NOW_MS)
        .unwrap();
    let removal = full.events().last().unwrap().clone();
    // A has the removal but not C's join (as an earlier version may have stored it; a merge now drops an
    // event whose author it does not know), B has C's join but not the removal: neither sees B removed.
    assert_eq!(
        with_b
            .merged(std::slice::from_ref(&removal), NOW_MS)
            .unwrap(),
        with_b
    );
    let a_view = stored_with(&with_b, &removal);
    assert!(a_view.members().is_member(b_identity.device_id()));
    assert!(with_c.members().is_member(b_identity.device_id()));
    let (directory, clock) = (SyncDirectory::default(), clock());
    let c_id = c_identity.device_id();
    let mut a = start(a_identity, &a_view, &directory, &clock).await;
    let mut b = start(b_identity, &with_c, &directory, &clock).await;

    let by_c: BTreeSet<DeviceId> = [c_id].into();
    b.host
        .wait_for("its removal", |s| s.contains(&Seen::Removed(by_c.clone())))
        .await;
    a.host
        .wait_for("the merged events", |s| {
            s.contains(&Seen::Members(full.events().len()))
        })
        .await;

    assert!(!a.host.seen().contains(&Seen::Up(b.id)));
    assert!(!b.host.seen().contains(&Seen::Up(a.id)));
    assert!(!a.node.group().members().is_member(b.id));
    a.node.stop().await;
    b.node.stop().await;
}

#[tokio::test]
async fn a_removed_member_with_a_stale_group_is_refused() {
    let (group, founder, member) = two_members();
    let signer = twin(&founder, &group);
    let removed = group.remove(&signer, member.device_id(), NOW_MS).unwrap();
    let (directory, clock) = (SyncDirectory::default(), clock());
    let mut a = start(founder, &removed, &directory, &clock).await;
    let mut b = start(member, &group, &directory, &clock).await;

    // Several fallbacks and retries: the stale device keeps trying and is refused each time.
    tokio::time::sleep(Duration::from_secs(1)).await;

    assert!(a.host.seen().is_empty(), "{:?}", a.host.seen());
    assert!(
        !b.host.seen().iter().any(|s| matches!(s, Seen::Up(_))),
        "{:?}",
        b.host.seen()
    );
    a.node.stop().await;
    b.node.stop().await;
}

#[tokio::test]
async fn each_slot_brings_new_names_nonce_and_hint() {
    let (group, founder) = founded();
    let (directory, clock) = (SyncDirectory::default(), clock());
    let mut a = start(founder, &group, &directory, &clock).await;
    let before = directory.listed().remove(0);

    clock.store(NOW_MS + SLOT_MS, Ordering::SeqCst);
    wait_until("a new registration", || {
        directory
            .listed()
            .first()
            .is_some_and(|found| found.instance != before.instance)
    })
    .await;

    let after = directory.listed().remove(0);
    let (old, new) = (
        from_txt(&before.txt).unwrap(),
        from_txt(&after.txt).unwrap(),
    );
    assert_ne!(old.hint, new.hint);
    assert_ne!(old.nonce, new.nonce);
    assert!(after.instance.starts_with("s-"));
    a.node.stop().await;
}

#[tokio::test]
async fn a_session_is_set_up_again_after_its_lifetime() {
    let (group, founder, member) = two_members();
    let (directory, clock) = (SyncDirectory::default(), clock());
    let timers = SessionTimers {
        rehandshake: Duration::from_millis(300),
        ..quick()
    };
    let mut a = start_with(founder, &group, &directory, &clock, timers).await;
    let mut b = start_with(member, &group, &directory, &clock, timers).await;

    a.host
        .wait_for("a new session", |s| {
            s.iter().filter(|seen| **seen == Seen::Up(b.id)).count() >= 2
        })
        .await;

    let renewed_a = a
        .host
        .seen()
        .contains(&Seen::Down(b.id, EndReason::Rehandshake));
    let renewed_b = b
        .host
        .seen()
        .contains(&Seen::Down(a.id, EndReason::Rehandshake));
    assert!(renewed_a || renewed_b);
    a.node.stop().await;
    b.node.stop().await;
}

#[test]
fn random_jitter_stays_within_its_bound() {
    let jitter = random_jitter();

    assert!((0..200).all(|_| jitter() <= JITTER_MAX));
}

#[tokio::test]
async fn the_host_can_refuse_a_session() {
    let (group, founder, member) = two_members();
    let (directory, clock) = (SyncDirectory::default(), clock());
    let mut a = start(founder, &group, &directory, &clock).await;
    let mut b = start(member, &group, &directory, &clock).await;
    a.host.wait_for("a session", is_up(b.id)).await;

    a.node.close_session(a.id); // no session with itself: nothing happens
    a.node.close_session(b.id);

    a.host
        .wait_for("the refusal", |s| {
            s.contains(&Seen::Down(b.id, EndReason::Refused))
        })
        .await;
    a.node.stop().await;
    b.node.stop().await;
}

#[tokio::test]
async fn a_strangers_announcement_at_a_members_address_does_not_keep_members_apart() {
    let (group, founder, member) = two_members();
    let (directory, clock) = (SyncDirectory::default(), clock());
    let stranger = SyncAdvert {
        versions: VersionRange::ours(),
        nonce: [7; 16],
        hint: [9; 8],
    };
    directory.list(FoundPeer {
        instance: "s-000000000000".to_owned(),
        txt: to_txt(&stranger),
        addrs: vec![(IpAddr::from([127, 0, 0, 1]), None)],
        port: 9,
    });

    let mut a = start(founder, &group, &directory, &clock).await;
    let mut b = start(member, &group, &directory, &clock).await;

    a.host.wait_for("a session", is_up(b.id)).await;
    b.host.wait_for("a session", is_up(a.id)).await;
    a.node.stop().await;
    b.node.stop().await;
}

#[tokio::test]
async fn sessions_close_when_their_network_is_no_longer_approved() {
    let (group, founder, member) = two_members();
    let (directory, clock) = (SyncDirectory::default(), clock());
    let mut a = start(founder, &group, &directory, &clock).await;
    let mut b = start(member, &group, &directory, &clock).await;
    a.host.wait_for("a session", is_up(b.id)).await;

    a.node
        .set_networks(Vec::new(), ApprovedNetworks::new())
        .await;

    a.host
        .wait_for("the session closed", |s| {
            s.contains(&Seen::Down(b.id, EndReason::Stopped))
        })
        .await;
    assert!(a.node.peers().is_empty());
    a.node.stop().await;
    b.node.stop().await;
}

#[tokio::test]
async fn a_rotation_that_cannot_be_made_is_reported_to_the_host() {
    let (group, founder, member) = two_members();
    let signer = twin(&founder, &group);
    let (directory, clock) = (SyncDirectory::default(), clock());
    let mut settings = config(founder, &group, &directory, &clock, quick());
    settings.tag_keys = settings.tag_keys.at_last_epoch();
    let host = Arc::new(Recorder::default());
    let mut node = SyncNode::start(settings, host.clone()).await.unwrap();

    let removed = group.remove(&signer, member.device_id(), NOW_MS).unwrap();
    node.update_group(&removed).await;

    host.wait_for("the failure", |s| {
        s.contains(&Seen::RotationFailed(SyncError::Exhausted))
    })
    .await;
    assert!(!host.seen().iter().any(|s| matches!(s, Seen::Keys(_))));
    assert_eq!(node.tag_keys().current_epoch(), u32::MAX);
    node.stop().await;
}

/// Moves `clock` on as time passes, so that the role fallback runs: the member waiting for the other side
/// to connect (which cannot find it, not holding the current key) connects itself after a while.
fn ticking(clock: &Arc<AtomicU64>) -> tokio::task::JoinHandle<()> {
    let clock = Arc::clone(clock);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(10)).await;
            clock.fetch_add(10, Ordering::SeqCst);
        }
    })
}

#[tokio::test]
async fn a_quarantined_device_keeps_hearing_the_members_and_learns_it_was_confirmed() {
    let (with_x, founder, x) = two_members();
    let (group, quarantined) = admitted(&with_x, &x);
    let signer = twin(&founder, &group);
    let q_id = quarantined.device_id();
    let (directory, clock) = (SyncDirectory::default(), clock());
    let mut a = start(founder, &group, &directory, &clock).await;
    let mut q = start(quarantined, &group, &directory, &clock).await;
    let ticker = ticking(&clock);
    a.host.wait_for("a session", is_up(q_id)).await;
    q.host.wait_for("a session", is_up(a.id)).await;

    // The device that added Q is removed: Q waits in quarantine, and its sessions carry no data.
    let without_x = group.remove(&signer, x.device_id(), NOW_MS).unwrap();
    assert!(without_x.members().is_quarantined(q_id));
    a.node.update_group(&without_x).await;
    q.host
        .wait_for("its quarantine", |s| {
            s.contains(&Seen::Members(without_x.events().len()))
        })
        .await;
    q.host
        .wait_for("the data session ends", |s| {
            s.iter()
                .any(|seen| matches!(seen, Seen::Down(peer, _) if *peer == a.id))
        })
        .await;
    // A session with no sender carries membership events only.
    let members_only = |from: &Device, to: DeviceId| {
        from.node.shared.peers().contains(&to) && from.node.sender(to).is_none()
    };
    let deadline = Instant::now() + WAIT;
    while !(members_only(&a, q_id) && members_only(&q, a.id)) {
        assert!(
            Instant::now() < deadline,
            "waited for a session for membership only: {:?} {:?} / {:?} {:?}",
            a.node.shared.peers(),
            a.host.seen(),
            q.node.shared.peers(),
            q.host.seen()
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(q.node.is_listening(), "a quarantined device is not removed");
    assert!(!q.host.seen().iter().any(|s| matches!(s, Seen::Removed(_))));
    let ups = |seen: &[Seen], peer: DeviceId| seen.iter().filter(|s| **s == Seen::Up(peer)).count();
    let (q_ups, a_ups) = (ups(&q.host.seen(), a.id), ups(&a.host.seen(), q_id));

    let confirmed = without_x.confirm(&signer, q_id, NOW_MS).unwrap();
    a.node.update_group(&confirmed).await;

    q.host
        .wait_for("its confirmation", |s| {
            s.contains(&Seen::Members(confirmed.events().len()))
        })
        .await;
    q.host
        .wait_for("data again", |s| ups(s, a.id) > q_ups)
        .await;
    a.host
        .wait_for("data again", |s| ups(s, q_id) > a_ups)
        .await;
    assert!(q.node.group().members().is_member(q_id));
    assert!(q.node.sender(a.id).is_some());
    // The confirmed device takes the members' epoch instead of making one nobody knows.
    wait_until("the members' epoch", || {
        q.node.tag_keys().current_key() == a.node.tag_keys().current_key()
    })
    .await;
    ticker.abort();
    a.node.stop().await;
    q.node.stop().await;
}

#[tokio::test]
async fn a_quarantined_device_starts_and_gets_no_tag_key() {
    let (with_x, founder, x) = two_members();
    let (group, quarantined) = admitted(&with_x, &x);
    let signer = twin(&founder, &group);
    let q_id = quarantined.device_id();
    let without_x = group.remove(&signer, x.device_id(), NOW_MS).unwrap();
    let (directory, clock) = (SyncDirectory::default(), clock());
    let mut a = start(founder, &without_x, &directory, &clock).await;
    let ticker = ticking(&clock);
    let mut q = start(quarantined, &without_x, &directory, &clock).await;

    wait_until("a session for membership only", || {
        a.node.shared.peers().contains(&q_id)
    })
    .await;
    assert!(q.node.is_listening());
    assert_eq!(q.node.tag_keys().current_epoch(), 0);
    assert!(!a.host.seen().contains(&Seen::Up(q_id)));
    assert!(
        q.host
            .seen()
            .iter()
            .all(|s| !matches!(s, Seen::Up(_) | Seen::Keys(_)))
    );
    ticker.abort();
    a.node.stop().await;
    q.node.stop().await;
}
