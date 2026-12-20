//! What a device announces for sync, and how members recognise each other's announcements.
//!
//! The TXT record holds only `v` (the versions the device speaks, `1` or `1-2`), `r` (the registration's
//! random nonce) and `h` (the device hint). A registration (random instance name, host name, port and nonce)
//! lasts one slot or until the network changes. A member recognises an announcement by computing the hint of
//! every other member under every tag key it accepts, for the slot before, the current one and the next.

use std::fmt::Write as _;

use super::slot::Slot;
use super::{MIN_SESSION_VERSION, SESSION_VERSION, SyncError};
use crate::base32;
use crate::identity::DeviceId;
use crate::membership::Membership;

/// The DNS-SD service type of sync.
pub const SYNC_SERVICE_TYPE: &str = "_supercy._tcp.local.";
/// Length of a registration's nonce.
pub const NONCE_LEN: usize = 16;
/// Length of a device hint.
pub const HINT_LEN: usize = 8;
const LABEL_BYTES: usize = 6;
const LABEL_PREFIX: &str = "s-";

/// The protocol versions a device speaks, oldest to newest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VersionRange {
    /// The oldest.
    pub min: u32,
    /// The newest.
    pub max: u32,
}

impl VersionRange {
    /// This build's versions.
    #[must_use]
    pub const fn ours() -> Self {
        Self {
            min: MIN_SESSION_VERSION,
            max: SESSION_VERSION,
        }
    }

    /// The newest version both ranges contain.
    #[must_use]
    pub fn best_common(self, theirs: Self) -> Option<u32> {
        let low = self.min.max(theirs.min);
        let high = self.max.min(theirs.max);
        (low <= high).then_some(high)
    }

    /// The range as 8 bytes, as bound into handshakes and sent at session start.
    #[must_use]
    pub fn to_bytes(self) -> [u8; 8] {
        let mut bytes = [0u8; 8];
        bytes[..4].copy_from_slice(&self.min.to_be_bytes());
        bytes[4..].copy_from_slice(&self.max.to_be_bytes());
        bytes
    }

    /// Reads [`Self::to_bytes`]; `None` for a malformed or empty range.
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let bytes: [u8; 8] = bytes.try_into().ok()?;
        let mut min = [0u8; 4];
        let mut max = [0u8; 4];
        min.copy_from_slice(&bytes[..4]);
        max.copy_from_slice(&bytes[4..]);
        Self::checked(u32::from_be_bytes(min), u32::from_be_bytes(max))
    }

    fn checked(min: u32, max: u32) -> Option<Self> {
        (min >= 1 && min <= max).then_some(Self { min, max })
    }

    fn to_text(self) -> String {
        if self.min == self.max {
            self.max.to_string()
        } else {
            format!("{}-{}", self.min, self.max)
        }
    }

    fn parse(text: &str) -> Option<Self> {
        let (min, max) = text.split_once('-').unwrap_or((text, text));
        Self::checked(min.parse().ok()?, max.parse().ok()?)
    }
}

/// One announcement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncAdvert {
    /// The versions the announcing device speaks; bound into the handshake.
    pub versions: VersionRange,
    /// The registration's random nonce; bound into the handshake.
    pub nonce: [u8; NONCE_LEN],
    /// The device hint.
    pub hint: [u8; HINT_LEN],
}

/// A record that is not an announcement this version can use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AdvertError {
    /// No version in common.
    #[error("the other device speaks another sync protocol version")]
    Version,
    /// A value is missing or malformed.
    #[error("the sync announcement is malformed")]
    Invalid,
}

/// The TXT record, as key-value pairs in a fixed order.
#[must_use]
pub fn to_txt(advert: &SyncAdvert) -> Vec<(String, String)> {
    vec![
        ("v".to_owned(), advert.versions.to_text()),
        ("r".to_owned(), base32::encode(&advert.nonce).to_string()),
        ("h".to_owned(), base32::encode(&advert.hint).to_string()),
    ]
}

/// Reads a TXT record. Unknown keys are ignored; a newer version may add some.
///
/// # Errors
///
/// Returns [`AdvertError`].
pub fn from_txt(txt: &[(String, String)]) -> Result<SyncAdvert, AdvertError> {
    let get = |key: &str| {
        txt.iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
            .ok_or(AdvertError::Invalid)
    };
    let versions = VersionRange::parse(get("v")?).ok_or(AdvertError::Invalid)?;
    if VersionRange::ours().best_common(versions).is_none() {
        return Err(AdvertError::Version);
    }
    Ok(SyncAdvert {
        versions,
        nonce: fixed(get("r")?)?,
        hint: fixed(get("h")?)?,
    })
}

fn fixed<const N: usize>(text: &str) -> Result<[u8; N], AdvertError> {
    let bytes = base32::decode(text).map_err(|_| AdvertError::Invalid)?;
    bytes
        .as_slice()
        .try_into()
        .map_err(|_| AdvertError::Invalid)
}

/// The hint of `device` in `slot` for the registration `nonce` under `tag_key`: the first [`HINT_LEN`] bytes
/// of BLAKE3-keyed(`tag_key`, device id ‖ slot ‖ nonce).
#[must_use]
pub fn device_hint(
    tag_key: &[u8; 32],
    device: DeviceId,
    slot: Slot,
    nonce: &[u8; NONCE_LEN],
) -> [u8; HINT_LEN] {
    let mut hasher = blake3::Hasher::new_keyed(tag_key);
    hasher.update(&device.0);
    hasher.update(&slot.to_bytes());
    hasher.update(nonce);
    let mut hint = [0u8; HINT_LEN];
    hint.copy_from_slice(&hasher.finalize().as_bytes()[..HINT_LEN]);
    hint
}

/// The member other than `me` that announced `advert`, and the slot its hint was made for, trying every key
/// in `keys` and the slots [`Slot::accepted`] around `now`. `None` for a stranger.
#[must_use]
pub fn recognise(
    advert: &SyncAdvert,
    members: &Membership,
    me: DeviceId,
    keys: &[&[u8; 32]],
    now: Slot,
) -> Option<(DeviceId, Slot)> {
    let slots = now.accepted();
    for key in keys {
        for slot in &slots {
            for device in members.members.keys().filter(|d| **d != me) {
                if device_hint(key, *device, *slot, &advert.nonce) == advert.hint {
                    return Some((*device, *slot));
                }
            }
        }
    }
    None
}

/// One registration: the names, nonce and slot announced until the slot ends or the network changes. The
/// port comes from the listening sockets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registration {
    /// The slot it was made for.
    pub slot: Slot,
    /// Its random nonce.
    pub nonce: [u8; NONCE_LEN],
    /// The random instance name.
    pub instance: String,
    /// The random host name, without `.local.`.
    pub host: String,
}

impl Registration {
    /// New random names and nonce for `slot`.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::Random`] when the system has no random bytes.
    pub fn new(slot: Slot) -> Result<Self, SyncError> {
        let mut nonce = [0u8; NONCE_LEN];
        getrandom::fill(&mut nonce).map_err(|_| SyncError::Random)?;
        Ok(Self {
            slot,
            nonce,
            instance: random_label()?,
            host: random_label()?,
        })
    }

    /// What `me` announces under `tag_key`.
    #[must_use]
    pub fn advert(&self, tag_key: &[u8; 32], me: DeviceId) -> SyncAdvert {
        SyncAdvert {
            versions: VersionRange::ours(),
            nonce: self.nonce,
            hint: device_hint(tag_key, me, self.slot, &self.nonce),
        }
    }
}

/// A random label such as `s-3f9a2c41d07e`.
///
/// # Errors
///
/// Returns [`SyncError::Random`] when the system has no random bytes.
pub fn random_label() -> Result<String, SyncError> {
    let mut bytes = [0u8; LABEL_BYTES];
    getrandom::fill(&mut bytes).map_err(|_| SyncError::Random)?;
    Ok(bytes
        .iter()
        .fold(String::from(LABEL_PREFIX), |mut label, b| {
            // Writing to a String cannot fail.
            let _ = write!(label, "{b:02x}");
            label
        }))
}

#[cfg(test)]
mod tests;
