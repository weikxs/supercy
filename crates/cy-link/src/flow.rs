//! Whole pairing sessions: the opening side ([`pair_open`]) and the joining side ([`pair_join`]).
//!
//! The order on the wire, after the Noise handshake with keys made for the window:
//!
//! 1. the pairing code is checked with SPAKE2 (the opener counts wrong codes; three close the window);
//! 2. the joiner, then the opener, introduce themselves with their long-term keys, each signing the
//!    handshake hash; the joiner checks the opener is the device its QR code or list entry named;
//! 3. both people compare the six-digit check code; the joiner's answer goes first;
//! 4. the opener sends the group; the joiner checks the opener belongs to it, certifies its new key for the
//!    group and signs its consent to be admitted by the opener, bound to this channel's handshake hash; the
//!    opener signs the joiner's `Join`, which carries that consent, and sends the events back; the joiner
//!    checks the opener admitted it, signs its name and sends it.
//!
//! The consent is what makes the join the opener's own: no other member can sign a join of the device again
//! (with an earlier stamp, say) and pass for the device that added it.
//!
//! Nothing about the group or either device's long-term keys is sent before the code is checked. Nothing is
//! stored here: each side hands the new group to its [`MembershipListener`] and returns it.

use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite};

use crate::channel::SecureChannel;
use crate::channel::message::{ErrorCode, Message};
use crate::group::Group;
use crate::identity::{DeviceId, full_fingerprint};
use crate::membership::Platform;

pub(crate) mod pair_data;
pub mod pair_join;
pub mod pair_open;
mod window_loop;

use pair_data::PairData;

/// How long to wait for the other side to close after the last message.
pub(crate) const LINGER: Duration = Duration::from_secs(1);

/// Told when a pairing changed the group, so the layer above can store it.
pub trait MembershipListener: Send + Sync {
    /// The group changed; `group` is the new value to keep.
    fn membership_changed(&self, group: &Group);
}

impl<F: Fn(&Group) + Send + Sync> MembershipListener for F {
    fn membership_changed(&self, group: &Group) {
        self(group);
    }
}

/// The other device, as shown to the person deciding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerInfo {
    /// Its identity.
    pub device: DeviceId,
    /// Its name.
    pub name: String,
    /// Its platform.
    pub platform: Platform,
    /// Its full fingerprint, for the people to compare.
    pub fingerprint: String,
}

impl PeerInfo {
    pub(crate) fn new(device: DeviceId, name: &str, platform: Platform) -> Self {
        Self {
            device,
            name: name.to_owned(),
            platform,
            fingerprint: full_fingerprint(device),
        }
    }
}

pub(crate) async fn send_error<S: AsyncRead + AsyncWrite + Unpin>(
    channel: &mut SecureChannel<S>,
    code: ErrorCode,
) {
    let _ = channel.send(&Message::Error(code).encode()).await;
}

pub(crate) async fn send_data<S: AsyncRead + AsyncWrite + Unpin>(
    channel: &mut SecureChannel<S>,
    data: &PairData,
) -> Result<(), ErrorCode> {
    channel
        .send(&Message::Data(data.encode()).encode())
        .await
        .map_err(|_| ErrorCode::Cancelled)
}

/// The next data message, skipping keepalives; the other side's stop code as the error.
pub(crate) async fn receive_data<S: AsyncRead + AsyncWrite + Unpin>(
    channel: &mut SecureChannel<S>,
) -> Result<PairData, ErrorCode> {
    loop {
        let bytes = channel.recv().await.map_err(|_| ErrorCode::Cancelled)?;
        match Message::decode(&bytes) {
            Some(Message::Data(inner)) => {
                return PairData::decode(&inner).ok_or(ErrorCode::Protocol);
            }
            Some(Message::Keepalive) => {}
            Some(Message::Error(code)) => return Err(code),
            _ => return Err(ErrorCode::Protocol),
        }
    }
}

/// Waits for the other person's agreement, skipping keepalives.
pub(crate) async fn receive_agreed<S: AsyncRead + AsyncWrite + Unpin>(
    channel: &mut SecureChannel<S>,
) -> Result<(), ErrorCode> {
    loop {
        let bytes = channel.recv().await.map_err(|_| ErrorCode::Cancelled)?;
        match Message::decode(&bytes) {
            Some(Message::Agreed) => return Ok(()),
            Some(Message::Keepalive) => {}
            Some(Message::Error(code)) => return Err(code),
            _ => return Err(ErrorCode::Protocol),
        }
    }
}

#[cfg(test)]
mod tests;
