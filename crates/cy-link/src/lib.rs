//! Pairing Supercy devices on the local network, and the secure channel between them.
//!
//! The pieces, from the bottom up:
//!
//! - [`identity`]: a device's signing key (Ed25519, its [`DeviceId`]) and static key (X25519, used in the
//!   Noise handshake), the certificate that binds the static key to the device and its group, and the short
//!   and full fingerprints people compare.
//! - [`membership`] and [`group`]: the group is a set of signed `Join`, `Remove`, `Confirm` and `Rename`
//!   events; every device computes the same member table from the same set, whatever order the events arrived
//!   in. Removals win over any stamp, a removed identity is refused forever, and devices added by a device
//!   that was later removed wait in quarantine until a member confirms them.
//! - [`channel`]: a Noise XX handshake (`Noise_XX_25519_ChaChaPoly_BLAKE2s`) with framing and size limits and
//!   version negotiation ([`Hello`]), the check of the pairing code inside the channel with SPAKE2 bound to
//!   the handshake hash (a recording allows no offline guessing, a relay between two channels fails), and the
//!   introductions with the long-term keys, sent only after the code is checked.
//! - [`invite`] and [`window`]: the QR code and the one-time code, and the time-limited pairing window that
//!   serves one connection at a time and closes after three wrong codes.
//! - [`lan`], [`transport`] and [`discovery`]: which network cards may be used (private addresses of physical
//!   cards only), listening, announcing the pairing window with mDNS (`_supercy-pair._tcp`, without device
//!   names) and finding it.
//! - [`flow`]: whole pairing sessions, the opening side and the joining side.
//! - [`session`]: the always-on sync session between members after pairing: a Noise KK handshake
//!   (`Noise_KK_25519_ChaChaPoly_BLAKE2s`) that only current members complete, announcements that only
//!   members can attribute (`_supercy._tcp`, rotating names and hints, a rotating tag key), approved networks
//!   only, padded records, and a [`SyncNode`] that hands opaque frames to the layer above.
//!
//! Nothing here stores anything: the layer above keeps the [`Identity`] secrets in the system keystore and the
//! [`Group`] wherever it keeps its data, and hears about changes through a [`MembershipListener`].
//!
//! # Runtime
//!
//! The network parts are `async` and run on tokio, inside this crate only; the engine stays free of threads
//! and timers. The FFI layer will own the runtime and drive these futures.

mod base32;
pub mod channel;
pub mod discovery;
pub mod flow;
pub mod group;
pub mod identity;
pub mod invite;
pub mod lan;
pub mod membership;
pub mod session;
pub mod transport;
pub mod window;

pub use channel::SecureChannel;
pub use channel::hello::Hello;
pub use discovery::{Discovery, LinkError, OpenedWindow, WindowDirectory};
pub use flow::pair_join::{JoinPairOutcome, Joiner, PairTarget, join_pair};
pub use flow::pair_open::{OpenerEvent, OpenerHost, PairOpener, PairOutcome, run_pair_window};
pub use flow::{MembershipListener, PeerInfo};
pub use group::{Group, GroupError, GroupId};
pub use identity::{DeviceId, Identity, IdentityError, NewDevice};
pub use invite::PairInvite;
pub use membership::{Member, MemberEvent, MemberKind, Membership, Newcomer, Platform};
pub use session::{SessionHost, SyncConfig, SyncNode, TagKeyRing};
pub use window::{CloseReason, PairingWindow, Timers};
