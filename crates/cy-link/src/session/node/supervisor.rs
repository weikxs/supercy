//! The task that owns the listening sockets and the announcement: it registers again every slot and on every
//! network or key change, takes connections, follows found announcements, and connects to the peers whose
//! turn it is.

use std::sync::Arc;

use tokio::sync::mpsc;

use super::shared::Shared;
use crate::lan::listen::{Incoming, Listeners};
use crate::session::advert::{Registration, VersionRange};
use crate::session::directory::{Advertised, Browse, SyncDiscovery};
use crate::session::gate::Candidate;
use crate::session::handshake::{
    HandshakeError, HandshakeParams, initiate, linger, refusal_linger, respond,
};
use crate::session::link;
use crate::session::network::{
    ApprovedNetworks, NetworkKey, NetworkObservation, approved_addresses,
};
use crate::session::slot::Slot;
use crate::transport::connect_lan;

/// What the service's owner asks of the supervisor.
pub(crate) enum Command {
    /// The cards' networks or the approved networks changed.
    Networks(Vec<NetworkObservation>, ApprovedNetworks),
    /// Register again (the tag key changed, or this device left the group).
    Reregister,
    /// Stop: withdraw the announcement and close the listening sockets.
    Stop,
}

/// The networks sync may use.
pub(crate) struct NetworkSettings {
    pub(crate) key: NetworkKey,
    pub(crate) approved: ApprovedNetworks,
    pub(crate) observations: Vec<NetworkObservation>,
}

/// A live registration: listening and announced.
pub(crate) struct Live {
    listeners: Listeners,
    _advertised: Advertised,
}

/// What the supervisor works with.
pub(crate) struct Supervisor {
    pub(crate) discovery: SyncDiscovery,
    pub(crate) networks: NetworkSettings,
    pub(crate) live: Option<Live>,
    pub(crate) browse: Browse,
    pub(crate) slot: Slot,
}

/// Listens and announces on the approved networks for the current slot; nothing when there is no approved
/// network or this device may not sync.
pub(crate) async fn register(
    shared: &Shared,
    discovery: &SyncDiscovery,
    networks: &NetworkSettings,
) -> (Option<Live>, Browse) {
    shared.set_registration(None, Vec::new(), None);
    let addrs = approved_addresses(
        &discovery.addresses(),
        &networks.observations,
        &networks.key,
        &networks.approved,
    );
    if addrs.is_empty() || !shared.is_active() {
        return (None, Browse::Off);
    }
    let slot = Slot::at(shared.now());
    let Ok(registration) = Registration::new(slot) else {
        return (None, Browse::Off);
    };
    let listeners = match Listeners::bind(&addrs).await {
        Ok(listeners) => listeners,
        Err(error) => {
            tracing::warn!(%error, "sync could not listen");
            return (None, Browse::Off);
        }
    };
    let port = listeners.port();
    let advert = registration.advert(&shared.current_key(), shared.me);
    let Some(advertised) = discovery.advertise(&addrs, port, &registration, &advert) else {
        return (None, Browse::Off);
    };
    let params = HandshakeParams {
        versions: VersionRange::ours(),
        slot,
        nonce: registration.nonce,
    };
    let browse = discovery.browse(&addrs, shared.timers.browse_poll);
    shared.set_registration(Some(params), addrs, Some(port));
    let live = Live {
        listeners,
        _advertised: advertised,
    };
    (Some(live), browse)
}

impl Supervisor {
    /// Drops the current registration, closes the sessions that no longer run on an approved network, then
    /// makes a new registration.
    async fn renew(&mut self, shared: &Shared) {
        self.live = None;
        self.browse = Browse::Off;
        shared.set_registration(None, Vec::new(), None);
        self.slot = Slot::at(shared.now());
        let approved = approved_addresses(
            &self.discovery.addresses(),
            &self.networks.observations,
            &self.networks.key,
            &self.networks.approved,
        );
        shared.close_off_network(&approved);
        let (live, browse) = register(shared, &self.discovery, &self.networks).await;
        self.live = live;
        self.browse = browse;
    }

    /// Runs until asked to stop, then withdraws everything.
    pub(crate) async fn run(mut self, shared: &Arc<Shared>, mut commands: mpsc::Receiver<Command>) {
        let mut tick = tokio::time::interval(shared.timers.tick);
        loop {
            tokio::select! {
                command = commands.recv() => match command {
                    Some(Command::Networks(observations, approved)) => {
                        self.networks.observations = observations;
                        self.networks.approved = approved;
                        self.renew(shared).await;
                    }
                    Some(Command::Reregister) => self.renew(shared).await,
                    Some(Command::Stop) | None => break,
                },
                incoming = accept(self.live.as_mut()) => spawn_inbound(shared, incoming),
                found = self.browse.next() => shared.found(found),
                _ = tick.tick() => {
                    if Slot::at(shared.now()) != self.slot {
                        self.renew(shared).await;
                    }
                    shared.rotate_if_due().await;
                    for candidate in shared.due() {
                        spawn_outbound(shared, candidate);
                    }
                }
            }
        }
        self.live = None;
        self.browse = Browse::Off;
        shared.set_registration(None, Vec::new(), None);
    }
}

/// The next connection; never returns while not listening.
async fn accept(live: Option<&mut Live>) -> Incoming {
    match live {
        Some(live) => match live.listeners.next().await {
            Some(incoming) => incoming,
            None => std::future::pending().await,
        },
        None => std::future::pending().await,
    }
}

fn spawn_inbound(shared: &Arc<Shared>, incoming: Incoming) {
    let task_shared = Arc::clone(shared);
    shared.spawn(async move { inbound(&task_shared, incoming).await });
}

fn spawn_outbound(shared: &Arc<Shared>, candidate: Candidate) {
    let task_shared = Arc::clone(shared);
    shared.spawn(async move { outbound(&task_shared, candidate).await });
}

/// Answers a connection: through the gate, then the handshake as responder within its time limit. A refused
/// first message keeps the connection open for a random while, as an accepted one would stay open waiting for
/// the session start; the permit is held meanwhile, so lingering counts against the gate's limits.
async fn inbound(shared: &Arc<Shared>, incoming: Incoming) {
    let addr = incoming.peer.ip();
    let Some(permit) = shared.gate_begin(addr) else {
        return;
    };
    let mut stream = incoming.stream;
    let local = stream.local_addr().ok().map(|socket| socket.ip());
    let result = match shared.responder_view() {
        Some((members, params)) => tokio::time::timeout(
            shared.timers.handshake,
            respond(
                &mut stream,
                shared.identity.exchange_secret(),
                &members,
                &params,
                &shared.replay,
            ),
        )
        .await
        .ok(),
        None => None,
    };
    let established = match result {
        Some(Ok(established)) => Some(established),
        Some(Err(HandshakeError::Refused)) => {
            linger(&mut stream, refusal_linger(shared.timers.start)).await;
            None
        }
        _ => None,
    };
    shared.gate_end(permit);
    if let Some(established) = established {
        shared.member_seen_at(established.peer, addr);
        let initiator = established.peer;
        link::run(shared, Box::new(stream), local, established, initiator).await;
    }
}

/// Connects to a found member and runs the handshake as initiator within its time limit.
async fn outbound(shared: &Arc<Shared>, candidate: Candidate) {
    let device = candidate.device;
    let Some(dx) = shared.member_dx(device) else {
        shared.attempt_failed(device);
        return;
    };
    let connected = connect_lan(&candidate.addrs, candidate.port, shared.timers.handshake).await;
    let Some(mut stream) = connected else {
        shared.attempt_failed(device);
        return;
    };
    let local = stream.local_addr().ok().map(|socket| socket.ip());
    let handshake = tokio::time::timeout(
        shared.timers.handshake,
        initiate(
            &mut stream,
            shared.identity.exchange_secret(),
            device,
            &dx,
            &candidate.params,
        ),
    )
    .await;
    if let Ok(Ok(established)) = handshake {
        shared.attempt_connected(device);
        link::run(shared, Box::new(stream), local, established, shared.me).await;
    } else {
        shared.attempt_failed(device);
    }
}
