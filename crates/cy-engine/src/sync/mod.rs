//! History sync in the engine: this device's sync secrets, its signed operation log, applying
//! what other devices send, and what to send them.
//!
//! The rules live in `cy-sync`; this module keeps them over the store. Nothing here opens a
//! socket or starts a timer: the runtime hands frames in ([`Engine::receive_sync`]) and asks for
//! frames to send ([`Engine::sync_hello`], [`Engine::sync_outbox`]).
//!
//! - `setup`: the secrets (the device identity in the system keystore; the group, tag keys,
//!   network key and approved networks sealed in the database) and their accessors.
//! - `view`: [`cy_sync::LocalView`] over the store; `apply`: the merge's instructions as one
//!   transaction.
//! - `local`: the operations this device signs when its history changes.
//! - `receive` and `send`: the two directions of a session; `hidden`: soft-deleted items.

mod apply;
mod codec;
mod hidden;
mod local;
mod receive;
mod send;
mod setup;
mod view;

use std::collections::BTreeMap;

use cy_link::session::{ApprovedNetworks, NetworkKey, TagKeyRing};
use cy_link::{DeviceId, Group, Identity};
use cy_sync::{CatchUpRequests, InboundBudget, OpAuthor, PauseReason, PauseWatch, Reassembler};

pub(crate) use hidden::Hidden;
pub use hidden::{HiddenItem, RECENTLY_HIDDEN_LIMIT};
pub use receive::{SyncFault, SyncReport};
pub use send::Frames;
pub(crate) use setup::load_sync;

/// Keystore account holding this device's sync identity (signing seed and exchange secret).
pub const SYNC_IDENTITY_ACCOUNT: &str = "sync-identity";

/// Meta records of sync.
pub(crate) const GROUP_KEY: &str = "sync-group";
pub(crate) const TAG_KEYS_KEY: &str = "sync-tag-keys";
pub(crate) const NETWORK_KEY_KEY: &str = "sync-network-key";
pub(crate) const NETWORKS_KEY: &str = "sync-networks";
pub(crate) const OP_SEQ_KEY: &str = "sync-op-seq";
pub(crate) const WATERMARK_KEY: &str = "sync-clear-watermark";
pub(crate) const PAUSED_PEERS_KEY: &str = "sync-paused-peers";
/// Present once the pushes an earlier version logged without a link to their item were dropped.
pub(crate) const LOG_LINKED_KEY: &str = "sync-log-linked";

/// This device's sync state: its secrets, its operation author, and what it watches about each
/// peer while running. Budgets and sessions are kept in memory only; paused peers are also
/// stored ([`PAUSED_PEERS_KEY`]), so a restart does not resume a peer the user has not looked at.
pub(crate) struct SyncState {
    pub(crate) identity: Identity,
    pub(crate) group: Group,
    pub(crate) tag_keys: TagKeyRing,
    pub(crate) network_key: NetworkKey,
    pub(crate) networks: ApprovedNetworks,
    pub(crate) author: OpAuthor,
    pub(crate) inbound: InboundBudget,
    pub(crate) watch: PauseWatch,
    pub(crate) requests: CatchUpRequests,
    pub(crate) paused_peers: BTreeMap<DeviceId, PauseReason>,
    pub(crate) sessions: BTreeMap<DeviceId, Session>,
}

/// One open session with a peer, as far as the engine is concerned.
#[derive(Debug, Default)]
pub(crate) struct Session {
    /// Puts chunked messages back together.
    pub(crate) reassembler: Reassembler,
    /// This device's operations up to this number were sent to the peer (known once its hello
    /// arrived).
    pub(crate) sent_through: Option<u64>,
    /// When a catch-up request went out; gaps do not ask again until its batch arrives or
    /// `REQUEST_RETRY_MS` passed.
    pub(crate) asked_at_ms: Option<u64>,
}
