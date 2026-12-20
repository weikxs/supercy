//! How two devices introduce themselves once the pairing code is checked: the long-term keys, the
//! certificate, the platform and the name, with a signature over this channel's handshake hash that proves
//! the sender holds the signing key and is on this channel.

use ciborium::Value;

use crate::group::is_valid_device_name;
use crate::identity::{DeviceId, verify};
use crate::membership::Platform;
use crate::membership::codec::{field, fixed, int, platform_code, platform_from_code, uint};

const PROOF_CONTEXT: &[u8] = b"supercy pair identity v1";
const KEY_DEVICE: u64 = 1;
const KEY_DX_PUBLIC: u64 = 2;
const KEY_DX_CERT: u64 = 3;
const KEY_PLATFORM: u64 = 4;
const KEY_NAME: u64 = 5;
const KEY_PROOF: u64 = 6;

/// Which side of the pairing introduces itself; part of the proof, so a proof cannot be reflected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The device that opened the window.
    Opener,
    /// The device that joins.
    Joiner,
}

impl Role {
    fn label(self) -> &'static [u8] {
        match self {
            Self::Opener => b"opener",
            Self::Joiner => b"joiner",
        }
    }
}

/// A device's introduction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Introduction {
    /// Its identity.
    pub device: DeviceId,
    /// Its long-term X25519 key.
    pub dx_public: [u8; 32],
    /// The certificate binding `dx_public` to it and the group; absent for a device that has no group yet.
    pub dx_cert: Option<[u8; 64]>,
    /// Its platform.
    pub platform: Platform,
    /// Its name.
    pub name: String,
    /// Its signature over the role, the handshake hash and `dx_public`.
    pub proof: [u8; 64],
}

/// The introduction could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the other device sent an unreadable introduction")]
pub struct IntroductionError;

/// What the proof signs.
#[must_use]
pub fn proof_message(role: Role, handshake_hash: &[u8; 32], dx_public: &[u8; 32]) -> Vec<u8> {
    [PROOF_CONTEXT, role.label(), handshake_hash, dx_public].concat()
}

impl Introduction {
    /// Whether the proof is the device's signature for `role` on the channel with `handshake_hash`.
    #[must_use]
    pub fn is_proved(&self, role: Role, handshake_hash: &[u8; 32]) -> bool {
        verify(
            self.device,
            &proof_message(role, handshake_hash, &self.dx_public),
            &self.proof,
        )
    }

    /// The CBOR value sent.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut pairs = vec![
            (int(KEY_DEVICE), Value::Bytes(self.device.0.to_vec())),
            (int(KEY_DX_PUBLIC), Value::Bytes(self.dx_public.to_vec())),
            (int(KEY_PLATFORM), int(platform_code(self.platform))),
            (int(KEY_NAME), Value::Text(self.name.clone())),
            (int(KEY_PROOF), Value::Bytes(self.proof.to_vec())),
        ];
        if let Some(cert) = self.dx_cert {
            pairs.push((int(KEY_DX_CERT), Value::Bytes(cert.to_vec())));
        }
        Value::Map(pairs)
    }

    /// Reads an introduction. Unknown fields are ignored.
    ///
    /// # Errors
    ///
    /// Returns [`IntroductionError`] for anything malformed, including a name that breaks the rules.
    pub fn from_value(value: &Value) -> Result<Self, IntroductionError> {
        let Value::Map(pairs) = value else {
            return Err(IntroductionError);
        };
        let get = |key: u64| field(pairs, key).map_err(|_| IntroductionError);
        let name = match get(KEY_NAME)? {
            Value::Text(name) if is_valid_device_name(name) => name.clone(),
            _ => return Err(IntroductionError),
        };
        let dx_cert = match field(pairs, KEY_DX_CERT) {
            Ok(cert) => Some(fixed(cert).map_err(|_| IntroductionError)?),
            Err(_) => None,
        };
        Ok(Self {
            device: DeviceId(fixed(get(KEY_DEVICE)?).map_err(|_| IntroductionError)?),
            dx_public: fixed(get(KEY_DX_PUBLIC)?).map_err(|_| IntroductionError)?,
            dx_cert,
            platform: platform_from_code(uint(get(KEY_PLATFORM)?).map_err(|_| IntroductionError)?),
            name,
            proof: fixed(get(KEY_PROOF)?).map_err(|_| IntroductionError)?,
        })
    }
}
