//! The always-on sync session between the members of a group: transport only. What travels in it is opaque
//! bytes for the layer above.
//!
//! The pieces, from the bottom up:
//!
//! - [`slot`] and [`advert`]: what a device announces with mDNS (`_supercy._tcp`): random instance and host
//!   names and a random port, new every hour ([`slot::SLOT_MS`]) and on every network change, and a TXT record
//!   with only the protocol versions (`v`), the registration's random nonce (`r`) and the device hint (`h`),
//!   the first 8 bytes of BLAKE3-keyed(tag key, device id ‖ slot ‖ `r`). There is no group tag; only members
//!   can tell which member an announcement is.
//! - [`tag_keys`] and [`rekey`]: the tag key in epochs. It rotates after every removal and every 30 days; the
//!   new key travels only inside sessions, to current members, with a notice signed by the member that made
//!   it. Old and new epochs are both accepted for a transition.
//! - [`network`]: sync listens and announces only on networks the person approved, named by a keyed hash of
//!   the network name and the gateway's hardware address, which the platform shell supplies.
//! - [`handshake`]: `Noise_KK_25519_ChaChaPoly_BLAKE2s`. The responder tries the first message against every
//!   current member's key (padded to [`crate::membership::MAX_GROUP_MEMBERS`] tries), the prologue binds the
//!   protocol, the responder's versions, the slot and the nonce, first messages are remembered per slot, and
//!   a refused first message gets a reply of the same size made of random bytes before the connection closes.
//! - [`frame`]: records padded to a few sizes, fixed-size heartbeats.
//! - [`gate`]: connection management: a global handshake rate, handshake slots reserved for addresses where
//!   members were seen, who initiates, which of two connections stays, retries.
//! - [`host`] and [`node`]: a running sync service ([`node::SyncNode`]) and the callbacks of the layer above
//!   ([`host::SessionHost`]).
//!
//! A session starts by exchanging and merging membership events; when either side is then not a member, the
//! events are handed to the layer above and the session closes before any application data. Stopping sync
//! closes every session, withdraws the announcement and closes the listening sockets.
//!
//! Platform shells: cy-link cannot read network names portably, so the shell reports each card's network
//! ([`network::NetworkObservation`]); on Windows it must not report cards whose network category is "Public",
//! so sync never listens there.

use std::sync::Arc;
use std::time::Duration;

pub mod advert;
pub mod directory;
pub mod frame;
pub mod gate;
pub mod handshake;
pub mod host;
mod link;
pub mod network;
pub mod node;
mod record;
pub mod rekey;
pub mod slot;
mod start;
pub mod tag_keys;

/// The newest session protocol version this build speaks.
pub const SESSION_VERSION: u32 = 1;
/// The oldest session protocol version this build accepts.
pub const MIN_SESSION_VERSION: u32 = 1;
/// From a connection to a finished handshake on the local network.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(3);
/// From a finished handshake to the end of the membership exchange.
pub const START_TIMEOUT: Duration = Duration::from_secs(10);
/// How often an idle session sends a heartbeat.
pub const HEARTBEAT: Duration = Duration::from_secs(30);
/// A session that receives nothing for this long is closed.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(90);
/// The device with the higher key initiates when no session came in for this long.
pub const ROLE_FALLBACK: Duration = Duration::from_secs(30);
/// A session is closed and set up again after this long.
pub const REHANDSHAKE_AFTER: Duration = Duration::from_secs(24 * 60 * 60);
/// A session is closed and set up again after this many bytes in both directions.
pub const REHANDSHAKE_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// How often the service checks slots, keys and peers to connect to.
pub const TICK: Duration = Duration::from_secs(5);
/// The longest random delay before sending application data.
pub const JITTER_MAX: Duration = Duration::from_millis(300);
/// The first wait before connecting again to a peer that did not answer.
pub const RETRY_MIN: Duration = Duration::from_secs(1);
/// The longest wait before connecting again.
pub const RETRY_MAX: Duration = Duration::from_secs(60);

/// The timers of the sync service. [`SessionTimers::default`] holds the design's values; tests shorten them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionTimers {
    /// From a connection to a finished handshake.
    pub handshake: Duration,
    /// From a finished handshake to the end of the membership exchange.
    pub start: Duration,
    /// Heartbeat interval.
    pub heartbeat: Duration,
    /// Silence after which a session closes.
    pub idle: Duration,
    /// Wait before the higher key initiates.
    pub role_fallback: Duration,
    /// Session lifetime before a new handshake.
    pub rehandshake: Duration,
    /// Bytes before a new handshake.
    pub rehandshake_bytes: u64,
    /// Housekeeping interval.
    pub tick: Duration,
    /// How often the in-memory directory is read (tests only; mDNS reports changes itself).
    pub browse_poll: Duration,
    /// First retry wait.
    pub retry_min: Duration,
    /// Longest retry wait.
    pub retry_max: Duration,
}

impl Default for SessionTimers {
    fn default() -> Self {
        Self {
            handshake: HANDSHAKE_TIMEOUT,
            start: START_TIMEOUT,
            heartbeat: HEARTBEAT,
            idle: IDLE_TIMEOUT,
            role_fallback: ROLE_FALLBACK,
            rehandshake: REHANDSHAKE_AFTER,
            rehandshake_bytes: REHANDSHAKE_BYTES,
            tick: TICK,
            browse_poll: TICK,
            retry_min: RETRY_MIN,
            retry_max: RETRY_MAX,
        }
    }
}

/// The delay before each application frame is sent; random in production, fixed in tests.
pub type Jitter = Arc<dyn Fn() -> Duration + Send + Sync>;

/// A random delay between zero and [`JITTER_MAX`].
#[must_use]
pub fn random_jitter() -> Jitter {
    Arc::new(|| {
        let mut bytes = [0u8; 2];
        if getrandom::fill(&mut bytes).is_err() {
            return JITTER_MAX;
        }
        let max = u16::try_from(JITTER_MAX.as_millis()).unwrap_or(u16::MAX);
        Duration::from_millis(u64::from(u16::from_be_bytes(bytes) % max.saturating_add(1)))
    })
}

/// No delay, for tests.
#[must_use]
pub fn no_jitter() -> Jitter {
    Arc::new(|| Duration::ZERO)
}

/// Why sync could not start or a sync step failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SyncError {
    /// No random bytes.
    #[error("the system random number generator is unavailable")]
    Random,
    /// This device is not a current member of the group.
    #[error("this device is not a current member of the group")]
    NotAMember,
    /// The epoch counter is exhausted; the group must be paired again.
    #[error("the group's key epochs are exhausted; pair the devices again")]
    Exhausted,
    /// Stored sync data could not be read.
    #[error("the stored sync keys are damaged; pair this device again")]
    Damaged,
}

pub use advert::{SyncAdvert, VersionRange};
pub use directory::{FoundPeer, SyncDirectory, SyncDiscovery};
pub use host::{EndReason, PeerSender, SendError, SessionHost};
pub use network::{ApprovedNetworks, NetworkId, NetworkKey, NetworkObservation};
pub use node::{SyncConfig, SyncNode};
pub use rekey::{RekeyEnvelope, RekeyError, RekeyNotice};
pub use slot::Slot;
pub use tag_keys::TagKeyRing;

#[cfg(test)]
pub(crate) mod testing;
