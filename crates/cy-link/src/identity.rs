//! A device's identity in a group.
//!
//! `DS` (Ed25519) is the long-term identity: the [`DeviceId`] is its public key. `DX` (X25519) is the static key
//! in Noise handshakes, bound to `DS` and to the group by a certificate. A device makes a new identity for
//! every group it joins, so a removal always concerns one old identity.

use std::fmt::{self, Write as _};

use cy_model::DeviceTag;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use crate::group::GroupId;

/// Domain separation for the DX certificate.
const DX_CERT_CONTEXT: &[u8] = b"supercy dx v1";
const KEY_LEN: usize = 32;
const TAG_LEN: usize = 8;
const SHORT_FINGERPRINT_LEN: usize = 2;
const FULL_FINGERPRINT_LEN: usize = 10;
/// Hex digits between dashes in the full fingerprint.
const FINGERPRINT_GROUP: usize = 4;
/// Length of [`Identity::secret_bytes`]: the signing seed, then the exchange secret.
pub const IDENTITY_SECRET_LEN: usize = 2 * KEY_LEN;

/// A device in a group: its Ed25519 public signing key.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DeviceId(pub [u8; 32]);

impl fmt::Debug for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DeviceId(")?;
        self.0[..4].iter().try_for_each(|b| write!(f, "{b:02x}"))?;
        write!(f, "…)")
    }
}

/// Why an identity could not be made or restored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum IdentityError {
    /// No random bytes for new keys.
    #[error("the system random number generator is unavailable")]
    RandomUnavailable,
    /// The stored keys have the wrong length.
    #[error("the stored device keys are damaged; pair this device again")]
    InvalidSecrets,
}

/// Keys made for joining a group whose id is not known yet: the joiner needs them for the handshake and
/// certifies them once the group is known.
pub struct NewDevice {
    signing_seed: Zeroizing<[u8; KEY_LEN]>,
    exchange: StaticSecret,
}

impl NewDevice {
    /// New random keys.
    ///
    /// # Errors
    ///
    /// Returns [`IdentityError::RandomUnavailable`] when the system has no random bytes.
    pub fn generate() -> Result<Self, IdentityError> {
        let mut signing_seed = Zeroizing::new([0u8; KEY_LEN]);
        let mut exchange = Zeroizing::new([0u8; KEY_LEN]);
        getrandom::fill(signing_seed.as_mut()).map_err(|_| IdentityError::RandomUnavailable)?;
        getrandom::fill(exchange.as_mut()).map_err(|_| IdentityError::RandomUnavailable)?;
        Ok(Self {
            signing_seed,
            exchange: StaticSecret::from(*exchange),
        })
    }

    /// The device id these keys give.
    #[must_use]
    pub fn device_id(&self) -> DeviceId {
        DeviceId(
            SigningKey::from_bytes(&self.signing_seed)
                .verifying_key()
                .to_bytes(),
        )
    }

    /// The X25519 secret, for the handshake.
    #[must_use]
    pub fn exchange_secret(&self) -> &StaticSecret {
        &self.exchange
    }

    /// Signs `message` with the new signing key.
    #[must_use]
    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        SigningKey::from_bytes(&self.signing_seed)
            .sign(message)
            .to_bytes()
    }

    /// The identity in `group_id`, with its certificate.
    #[must_use]
    pub fn into_identity(self, group_id: &GroupId) -> Identity {
        let exchange = Zeroizing::new(self.exchange.to_bytes());
        Identity::from_seeds(&self.signing_seed, &exchange, group_id)
    }
}

impl fmt::Debug for NewDevice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "NewDevice({})", short_fingerprint(self.device_id()))
    }
}

/// This device's keys in one group. The secrets are wiped from memory when dropped and never shown by
/// `Debug`.
pub struct Identity {
    signing: SigningKey,
    exchange: StaticSecret,
    dx_cert: [u8; 64],
}

impl Identity {
    /// New random keys for `group_id`.
    ///
    /// # Errors
    ///
    /// Returns [`IdentityError::RandomUnavailable`] when the system has no random bytes.
    pub fn generate(group_id: &GroupId) -> Result<Self, IdentityError> {
        Ok(NewDevice::generate()?.into_identity(group_id))
    }

    /// The identity with these keys. Ed25519 signatures are deterministic, so the certificate is the same every
    /// time.
    #[must_use]
    pub fn from_seeds(
        signing_seed: &[u8; KEY_LEN],
        exchange_secret: &[u8; KEY_LEN],
        group_id: &GroupId,
    ) -> Self {
        let signing = SigningKey::from_bytes(signing_seed);
        let exchange = StaticSecret::from(*exchange_secret);
        let dx_public = PublicKey::from(&exchange).to_bytes();
        let dx_cert = signing
            .sign(&dx_cert_message(group_id, &dx_public))
            .to_bytes();
        Self {
            signing,
            exchange,
            dx_cert,
        }
    }

    /// The private keys, for the system keystore: the signing seed, then the exchange secret. Never log them.
    #[must_use]
    pub fn secret_bytes(&self) -> Zeroizing<[u8; IDENTITY_SECRET_LEN]> {
        let mut bytes = Zeroizing::new([0u8; IDENTITY_SECRET_LEN]);
        let signing = Zeroizing::new(self.signing.to_bytes());
        let exchange = Zeroizing::new(self.exchange.to_bytes());
        bytes[..KEY_LEN].copy_from_slice(signing.as_ref());
        bytes[KEY_LEN..].copy_from_slice(exchange.as_ref());
        bytes
    }

    /// Restores the identity from [`Self::secret_bytes`] for the group it belongs to.
    ///
    /// # Errors
    ///
    /// Returns [`IdentityError::InvalidSecrets`] when `bytes` has the wrong length.
    pub fn from_secret_bytes(bytes: &[u8], group_id: &GroupId) -> Result<Self, IdentityError> {
        if bytes.len() != IDENTITY_SECRET_LEN {
            return Err(IdentityError::InvalidSecrets);
        }
        let mut signing = Zeroizing::new([0u8; KEY_LEN]);
        let mut exchange = Zeroizing::new([0u8; KEY_LEN]);
        signing.copy_from_slice(&bytes[..KEY_LEN]);
        exchange.copy_from_slice(&bytes[KEY_LEN..]);
        Ok(Self::from_seeds(&signing, &exchange, group_id))
    }

    /// The public signing key, which names this device.
    #[must_use]
    pub fn device_id(&self) -> DeviceId {
        DeviceId(self.signing.verifying_key().to_bytes())
    }

    /// The X25519 public key used in handshakes.
    #[must_use]
    pub fn dx_public(&self) -> [u8; 32] {
        PublicKey::from(&self.exchange).to_bytes()
    }

    /// The signature binding [`Self::dx_public`] to this device and the group.
    #[must_use]
    pub fn dx_cert(&self) -> [u8; 64] {
        self.dx_cert
    }

    /// The X25519 secret, for the handshake.
    #[must_use]
    pub fn exchange_secret(&self) -> &StaticSecret {
        &self.exchange
    }

    /// Signs `message` with `DS`.
    #[must_use]
    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.signing.sign(message).to_bytes()
    }
}

impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Identity({})", short_fingerprint(self.device_id()))
    }
}

/// Whether `signature` is `device`'s signature of `message`. Uses strict verification, which rejects
/// malleable signatures and weak keys.
#[must_use]
pub fn verify(device: DeviceId, message: &[u8], signature: &[u8; 64]) -> bool {
    VerifyingKey::from_bytes(&device.0).is_ok_and(|key| {
        key.verify_strict(message, &Signature::from_bytes(signature))
            .is_ok()
    })
}

/// Whether `dx_cert` binds `dx_public` to `device` in `group_id`.
#[must_use]
pub fn verify_dx_cert(
    device: DeviceId,
    group_id: &GroupId,
    dx_public: &[u8; 32],
    dx_cert: &[u8; 64],
) -> bool {
    verify(device, &dx_cert_message(group_id, dx_public), dx_cert)
}

fn dx_cert_message(group_id: &GroupId, dx_public: &[u8; 32]) -> Vec<u8> {
    [DX_CERT_CONTEXT, group_id, dx_public].concat()
}

/// The device part of this device's clock stamps.
#[must_use]
pub fn device_tag(device: DeviceId) -> DeviceTag {
    let mut tag = [0u8; TAG_LEN];
    tag.copy_from_slice(&id_hash(device)[..TAG_LEN]);
    DeviceTag(tag)
}

/// Four hex digits that tell same-named devices apart in lists, such as `7F3A`.
#[must_use]
pub fn short_fingerprint(device: DeviceId) -> String {
    hex(&id_hash(device)[..SHORT_FINGERPRINT_LEN])
}

/// Twenty hex digits in groups of four, compared by people when pairing and on the devices page, such as
/// `7F3A-91C2-0B5E-44D8-A1F0`.
#[must_use]
pub fn full_fingerprint(device: DeviceId) -> String {
    let digits = hex(&id_hash(device)[..FULL_FINGERPRINT_LEN]);
    digits
        .as_bytes()
        .chunks(FINGERPRINT_GROUP)
        .map(|group| String::from_utf8_lossy(group).into_owned())
        .collect::<Vec<_>>()
        .join("-")
}

/// Whether `text` looks like a short fingerprint: four upper-case hex digits.
#[must_use]
pub fn is_short_fingerprint(text: &str) -> bool {
    text.len() == 2 * SHORT_FINGERPRINT_LEN
        && text
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase())
}

fn id_hash(device: DeviceId) -> [u8; 32] {
    *blake3::hash(&device.0).as_bytes()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, b| {
        // Writing to a String cannot fail.
        let _ = write!(text, "{b:02X}");
        text
    })
}

#[cfg(test)]
mod tests;
