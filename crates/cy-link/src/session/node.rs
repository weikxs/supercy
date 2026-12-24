//! A running sync service: [`SyncNode::start`] listens and announces on the approved networks, connects to
//! the members it finds, and hands what arrives to a [`SessionHost`]; [`SyncNode::stop`] closes every session,
//! withdraws the announcement and closes the listening sockets.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use super::directory::SyncDiscovery;
use super::host::{HOST_QUEUE, PeerSender, SessionHost, deliver};
use super::network::{ApprovedNetworks, NetworkKey, NetworkObservation};
use super::slot::Slot;
use super::tag_keys::TagKeyRing;
use super::{Jitter, SessionTimers, SyncError, random_jitter};
use crate::flow::pair_open::WallClock;
use crate::group::Group;
use crate::identity::{DeviceId, Identity};

pub(crate) mod shared;
mod supervisor;

use shared::{Parts, Shared};
use supervisor::{Command, NetworkSettings, Supervisor, register};

/// Commands waiting for the supervisor.
const COMMAND_QUEUE: usize = 8;
/// How long stopping waits for sessions to send their closing record.
const STOP_LINGER: Duration = Duration::from_secs(3);

/// What a sync service needs.
pub struct SyncConfig {
    /// This device's keys in the group.
    pub identity: Arc<Identity>,
    /// The group as stored.
    pub group: Group,
    /// The tag keys as stored.
    pub tag_keys: TagKeyRing,
    /// The key that names networks on this device.
    pub network_key: NetworkKey,
    /// The networks the person approved for sync.
    pub approved: ApprovedNetworks,
    /// The networks of the cards now, as the platform shell reports them.
    pub networks: Vec<NetworkObservation>,
    /// Where to announce and find devices.
    pub discovery: SyncDiscovery,
    /// The timers.
    pub timers: SessionTimers,
    /// The wall clock in Unix milliseconds.
    pub clock: WallClock,
    /// The delay before each application frame.
    pub jitter: Jitter,
}

impl SyncConfig {
    /// A configuration with the design's timers, the system clock, random jitter and no approved network
    /// yet.
    #[must_use]
    pub fn new(
        identity: Arc<Identity>,
        group: Group,
        tag_keys: TagKeyRing,
        network_key: NetworkKey,
        discovery: SyncDiscovery,
    ) -> Self {
        Self {
            identity,
            group,
            tag_keys,
            network_key,
            approved: ApprovedNetworks::new(),
            networks: Vec::new(),
            discovery,
            timers: SessionTimers::default(),
            clock: Arc::new(system_now_ms),
            jitter: random_jitter(),
        }
    }
}

fn system_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

/// A running sync service. Dropping it ends every task; [`Self::stop`] ends them in order.
pub struct SyncNode {
    shared: Arc<Shared>,
    supervisor: Mutex<Option<JoinHandle<()>>>,
    delivery: JoinHandle<()>,
}

impl SyncNode {
    /// Starts sync: listens and announces at once when a card is on an approved network. A quarantined
    /// device starts too, with sessions that carry only membership events until a member confirms it.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::NotAMember`] when this device is neither a current member of the group nor
    /// quarantined in it.
    pub async fn start(config: SyncConfig, host: Arc<dyn SessionHost>) -> Result<Self, SyncError> {
        if !shared::is_in_group(&config.group.members(), config.identity.device_id()) {
            return Err(SyncError::NotAMember);
        }
        let (host_queue, host_items) = mpsc::channel(HOST_QUEUE);
        let (commands, command_queue) = mpsc::channel(COMMAND_QUEUE);
        let shared = Arc::new(Shared::new(Parts {
            identity: config.identity,
            group: config.group,
            ring: config.tag_keys,
            clock: config.clock,
            timers: config.timers,
            jitter: config.jitter,
            host: host_queue,
            commands,
        }));
        let delivery = tokio::spawn(async move { deliver(host.as_ref(), host_items).await });
        let networks = NetworkSettings {
            key: config.network_key,
            approved: config.approved,
            observations: config.networks,
        };
        let (live, browse) = register(&shared, &config.discovery, &networks).await;
        let supervisor = Supervisor {
            discovery: config.discovery,
            networks,
            live,
            browse,
            slot: Slot::at(shared.now()),
        };
        let task_shared = Arc::clone(&shared);
        let supervisor = tokio::spawn(async move {
            supervisor.run(&task_shared, command_queue).await;
        });
        Ok(Self {
            shared,
            supervisor: Mutex::new(Some(supervisor)),
            delivery,
        })
    }

    /// Whether sync listens and announces now. `false` after [`Self::stop`], when no card is on an approved
    /// network, and after this device was removed.
    #[must_use]
    pub fn is_listening(&self) -> bool {
        self.shared.is_listening()
    }

    /// The port sync listens on, if it listens.
    #[must_use]
    pub fn port(&self) -> Option<u16> {
        self.shared.port()
    }

    /// The members with a session that carries application data now.
    #[must_use]
    pub fn peers(&self) -> Vec<DeviceId> {
        self.shared.data_peers()
    }

    /// Sends frames to `peer` over its current session; `None` when there is none, or it carries only
    /// membership events (one of the two is quarantined).
    #[must_use]
    pub fn sender(&self, peer: DeviceId) -> Option<PeerSender> {
        self.shared
            .data_sender(peer)
            .map(|queue| PeerSender { peer, queue })
    }

    /// Closes the session with `peer`, if there is one, because the layer above refused it (for example, it
    /// paused sync with the peer). The peer may connect again later; the layer above refuses it again.
    pub fn close_session(&self, peer: DeviceId) {
        self.shared.close_peer(peer);
    }

    /// The group as this service knows it.
    #[must_use]
    pub fn group(&self) -> Group {
        self.shared.group()
    }

    /// The tag keys as this service knows them.
    #[must_use]
    pub fn tag_keys(&self) -> TagKeyRing {
        self.shared.ring()
    }

    /// Takes a changed group from the layer above, such as one with a removal this device signed: sessions
    /// with devices that are no longer members close (each told who removed it), the events go to the other
    /// members, and the tag key rotates when a device was removed.
    pub async fn update_group(&self, group: &Group) {
        self.shared.adopt_group(group).await;
    }

    /// The cards' networks or the approved networks changed: sync registers again with new names, nonce and
    /// port, on the approved networks only.
    pub async fn set_networks(
        &self,
        networks: Vec<NetworkObservation>,
        approved: ApprovedNetworks,
    ) {
        self.shared
            .command(Command::Networks(networks, approved))
            .await;
    }

    /// Stops sync: closes every session, withdraws the announcement and closes the listening sockets. The
    /// host still hears about the sessions that end.
    pub async fn stop(&mut self) {
        self.shutdown().await;
    }

    /// [`Self::stop`] through a shared reference, for a node the layer above keeps behind an [`Arc`].
    pub async fn shutdown(&self) {
        self.shared.stop_sessions();
        self.shared.command(Command::Stop).await;
        let supervisor = self
            .supervisor
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(supervisor) = supervisor {
            let _ = supervisor.await;
        }
        self.shared.finish_tasks(STOP_LINGER).await;
    }
}

impl Drop for SyncNode {
    fn drop(&mut self) {
        let supervisor = self
            .supervisor
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(supervisor) = supervisor {
            supervisor.abort();
        }
        self.shared.abort_tasks();
        self.delivery.abort();
    }
}

#[cfg(test)]
mod tests;
