//! The handshake of a sync session: `Noise_KK_25519_ChaChaPoly_BLAKE2s`.
//!
//! Both sides know each other's static key from the member table. The initiator's first message (its
//! ephemeral key and the tag of an empty payload) already proves it holds a member's static key; the
//! responder learns which member by trying the message against every current member's key, always
//! [`MAX_GROUP_MEMBERS`] tries whatever the group's size, so the time taken does not depend on who connects.
//!
//! The prologue binds the protocol name, the responder's version range, the slot and the nonce of the
//! responder's registration (published in its TXT record): a first message recorded under another
//! registration or in another slot fails. Within the slot, the responder remembers the ephemeral keys of the
//! first messages it accepted ([`ReplayCache`]). The first message's payload must be empty, and nothing but
//! the replay cache changes before the handshake completes. A refused first message — unknown key, replayed,
//! malformed — gets a reply of the reply's size (a fresh X25519 public key and random bytes, like a real
//! reply), and the caller keeps the connection open for a random while ([`linger`], [`refusal_linger`]) as an
//! accepted one would stay open, so a stranger cannot tell a refusal from a reply it cannot read.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Mutex;
use std::time::Duration;

use snow::{Builder, HandshakeState, StatelessTransportState};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use super::advert::{NONCE_LEN, VersionRange};
use super::frame::{read_frame, write_frame};
use super::slot::Slot;
use crate::identity::DeviceId;
use crate::membership::MAX_GROUP_MEMBERS;

const KK_PARAMS: &str = "Noise_KK_25519_ChaChaPoly_BLAKE2s";
/// The protocol name at the start of every session prologue.
const PROLOGUE_LABEL: &[u8] = b"supercy/1 session kk ";
/// The first message: the initiator's ephemeral key and the tag of its empty payload.
pub const MSG1_LEN: usize = 48;
/// The reply: the responder's ephemeral key and the tag of its empty payload.
pub const MSG2_LEN: usize = 48;
const KEY_LEN: usize = 32;
/// What a lingering refused connection reads at a time, to discard it.
const LINGER_BUFFER: usize = 512;
/// The most first messages remembered per slot; beyond it, new ones are refused until the slot ends.
pub const REPLAY_CAPACITY: usize = 4096;
/// The base point of X25519: a valid public key nobody is a member with, for the padding tries.
const DECOY_KEY: [u8; KEY_LEN] = {
    let mut key = [0u8; KEY_LEN];
    key[0] = 9;
    key
};

/// What both sides bind into the handshake: the responder's versions, slot and registration nonce.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandshakeParams {
    /// The responder's version range, as announced.
    pub versions: VersionRange,
    /// The responder's registration slot.
    pub slot: Slot,
    /// The responder's registration nonce.
    pub nonce: [u8; NONCE_LEN],
}

impl HandshakeParams {
    /// The prologue: protocol name, versions, slot and nonce.
    #[must_use]
    pub fn prologue(&self) -> Vec<u8> {
        [
            PROLOGUE_LABEL,
            &self.versions.to_bytes(),
            &self.slot.to_bytes(),
            &self.nonce,
        ]
        .concat()
    }
}

/// Why a handshake failed. The connection is closed afterwards.
#[derive(Debug, thiserror::Error)]
pub enum HandshakeError {
    /// The connection broke or closed.
    #[error("the connection was lost")]
    Io(#[from] std::io::Error),
    /// The other side is not a member, replayed a message, or does not know us.
    #[error("the other device did not accept the connection")]
    Refused,
    /// The handshake library failed.
    #[error("the secure connection could not be set up")]
    Noise,
}

/// A finished handshake.
pub struct Established {
    /// The member on the other side, proved by its static key.
    pub peer: DeviceId,
    /// The transport keys.
    pub transport: StatelessTransportState,
    /// The Noise handshake hash; it names the session.
    pub handshake_hash: [u8; 32],
}

impl fmt::Debug for Established {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Established")
            .field("peer", &self.peer)
            .finish_non_exhaustive()
    }
}

/// The ephemeral keys of the first messages accepted, per slot.
#[derive(Debug, Default)]
pub struct ReplayCache {
    seen: BTreeMap<Slot, BTreeSet<[u8; KEY_LEN]>>,
}

impl ReplayCache {
    /// Records the ephemeral key of a first message accepted in `slot`; `false` when it was seen before or the
    /// slot holds [`REPLAY_CAPACITY`] keys. Slots other than `slot` and its neighbours are forgotten.
    pub fn record(&mut self, slot: Slot, ephemeral: [u8; KEY_LEN]) -> bool {
        self.seen.retain(|kept, _| kept.is_near(slot));
        let seen = self.seen.entry(slot).or_default();
        if seen.len() >= REPLAY_CAPACITY {
            return false;
        }
        seen.insert(ephemeral)
    }
}

fn noise<E>(_: E) -> HandshakeError {
    HandshakeError::Noise
}

fn builder<'a>(key: &'a [u8], prologue: &'a [u8]) -> Result<Builder<'a>, HandshakeError> {
    let params = KK_PARAMS.parse().map_err(noise)?;
    Builder::new(params)
        .local_private_key(key)
        .and_then(|b| b.prologue(prologue))
        .map_err(noise)
}

/// Runs the initiator's side towards `peer`, whose static key is `peer_dx`, with the responder's `params`.
/// The caller limits how long it may take.
///
/// # Errors
///
/// Returns [`HandshakeError::Refused`] when the reply cannot be read: the responder does not count us as a
/// member, or the parameters are not its current ones.
pub async fn initiate<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    local: &StaticSecret,
    peer: DeviceId,
    peer_dx: &[u8; 32],
    params: &HandshakeParams,
) -> Result<Established, HandshakeError> {
    let key = Zeroizing::new(local.to_bytes());
    let prologue = params.prologue();
    let mut state = builder(&key[..], &prologue)?
        .remote_public_key(peer_dx)
        .and_then(Builder::build_initiator)
        .map_err(noise)?;
    let mut first = [0u8; MSG1_LEN];
    let len = state.write_message(&[], &mut first).map_err(noise)?;
    write_frame(stream, &first[..len]).await?;
    let reply = read_frame(stream).await?;
    let mut payload = [0u8; MSG2_LEN];
    let read = state
        .read_message(&reply, &mut payload)
        .map_err(|_| HandshakeError::Refused)?;
    if read != 0 {
        return Err(HandshakeError::Refused);
    }
    established(peer, state)
}

/// Runs the responder's side: reads the first message, tries it against `members` (each with its static key)
/// under `params`, and replies. A refused first message gets a decoy reply and the connection is shut down.
/// The caller limits how long it may take.
///
/// # Errors
///
/// Returns [`HandshakeError::Refused`] for a first message from no current member, a replayed or malformed
/// one, or a non-empty payload.
pub async fn respond<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    local: &StaticSecret,
    members: &[(DeviceId, [u8; 32])],
    params: &HandshakeParams,
    replay: &Mutex<ReplayCache>,
) -> Result<Established, HandshakeError> {
    let first = read_frame(stream).await?;
    let Some((peer, mut state)) = accept_first(local, members, params, &first, replay) else {
        refuse(stream).await;
        return Err(HandshakeError::Refused);
    };
    let mut second = [0u8; MSG2_LEN];
    let len = state.write_message(&[], &mut second).map_err(noise)?;
    write_frame(stream, &second[..len]).await?;
    established(peer, state)
}

/// The member whose key reads `first`, after trying all of them (padded to [`MAX_GROUP_MEMBERS`]).
fn accept_first(
    local: &StaticSecret,
    members: &[(DeviceId, [u8; 32])],
    params: &HandshakeParams,
    first: &[u8],
    replay: &Mutex<ReplayCache>,
) -> Option<(DeviceId, HandshakeState)> {
    if first.len() != MSG1_LEN || members.len() > MAX_GROUP_MEMBERS {
        return None;
    }
    let key = Zeroizing::new(local.to_bytes());
    let prologue = params.prologue();
    let decoys = MAX_GROUP_MEMBERS - members.len();
    let tries = members
        .iter()
        .map(|(device, dx)| (Some(*device), *dx))
        .chain(std::iter::repeat_n((None, DECOY_KEY), decoys));
    let mut found = None;
    for (device, dx) in tries {
        // Every try runs, also after a match, so the work does not depend on who connects.
        let state = try_member(&key[..], &prologue, &dx, first);
        if found.is_none()
            && let (Some(device), Some(state)) = (device, state)
        {
            found = Some((device, state));
        }
    }
    let (device, state) = found?;
    let mut ephemeral = [0u8; KEY_LEN];
    ephemeral.copy_from_slice(&first[..KEY_LEN]);
    let fresh = replay
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .record(params.slot, ephemeral);
    fresh.then_some((device, state))
}

fn try_member(key: &[u8], prologue: &[u8], dx: &[u8; 32], first: &[u8]) -> Option<HandshakeState> {
    let mut state = builder(key, prologue)
        .ok()?
        .remote_public_key(dx)
        .and_then(Builder::build_responder)
        .ok()?;
    let mut payload = [0u8; MSG1_LEN];
    let len = state.read_message(first, &mut payload).ok()?;
    (len == 0).then_some(state)
}

/// Sends a decoy reply; the caller decides how long the connection stays open ([`linger`]).
async fn refuse<S: AsyncWrite + Unpin>(stream: &mut S) {
    let reply = decoy_reply();
    let _ = write_frame(stream, &reply).await;
}

/// Keeps a refused connection open for `limit`, reading and discarding what arrives, unless the other side
/// closes first; then closes it.
pub async fn linger<S: AsyncRead + AsyncWrite + Unpin>(stream: &mut S, limit: Duration) {
    let mut sink = [0u8; LINGER_BUFFER];
    let drain = async {
        while let Ok(read) = stream.read(&mut sink).await {
            if read == 0 {
                break;
            }
        }
    };
    let _ = tokio::time::timeout(limit, drain).await;
    let _ = stream.shutdown().await;
}

/// How long a refused connection stays open: a random time from half of `max` to `max`, where `max` is how
/// long an accepted one waits for the session start.
#[must_use]
pub fn refusal_linger(max: Duration) -> Duration {
    let mut bytes = [0u8; 2];
    // Without random bytes the longest wait is used.
    let random = if getrandom::fill(&mut bytes).is_ok() {
        u16::from_be_bytes(bytes)
    } else {
        u16::MAX
    };
    linger_for(max, random)
}

/// Half of `max`, plus the share `random / u16::MAX` of the other half.
fn linger_for(max: Duration, random: u16) -> Duration {
    let half = max / 2;
    let extra = half
        .checked_mul(u32::from(random))
        .map_or(half, |scaled| scaled / u32::from(u16::MAX));
    half + extra
}

/// A reply indistinguishable from a real one by anyone who cannot read it: a fresh X25519 public key (a
/// point on the curve, as a real ephemeral key is) and random bytes in place of the tag.
#[must_use]
pub fn decoy_reply() -> [u8; MSG2_LEN] {
    let mut reply = [0u8; MSG2_LEN];
    let mut secret = Zeroizing::new([0u8; KEY_LEN]);
    // Without random bytes the reply stays zero: the connection is refused all the same.
    if getrandom::fill(secret.as_mut()).is_ok() && getrandom::fill(&mut reply[KEY_LEN..]).is_ok() {
        let public = PublicKey::from(&StaticSecret::from(*secret));
        reply[..KEY_LEN].copy_from_slice(public.as_bytes());
    }
    reply
}

fn established(peer: DeviceId, state: HandshakeState) -> Result<Established, HandshakeError> {
    let handshake_hash: [u8; 32] = state.get_handshake_hash().try_into().map_err(noise)?;
    let transport = state.into_stateless_transport_mode().map_err(noise)?;
    Ok(Established {
        peer,
        transport,
        handshake_hash,
    })
}

#[cfg(test)]
mod tests;
