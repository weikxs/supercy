//! What each side says in the Noise handshake: only the protocol versions it speaks. Nothing that identifies
//! the device travels before the pairing code is checked.

use ciborium::Value;

use super::MAX_CBOR_DEPTH;
use crate::membership::codec::{field, uint};

const KEY_VERSIONS: u64 = 1;
const MAX_VERSIONS: usize = 16;
/// The largest payload read: it arrives before anything is proved, and ours is a few bytes.
const MAX_HELLO: usize = 1024;

/// A side's handshake payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hello {
    /// The protocol versions it speaks.
    pub versions: Vec<u32>,
}

/// The handshake payload could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the other device sent an unreadable handshake")]
pub struct HelloError;

impl Hello {
    /// This build's payload.
    #[must_use]
    pub fn ours() -> Self {
        Self {
            versions: super::SUPPORTED_VERSIONS.to_vec(),
        }
    }

    /// The CBOR sent in the handshake.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let int = |n: u64| Value::Integer(n.into());
        let versions = self.versions.iter().map(|v| int(u64::from(*v))).collect();
        let value = Value::Map(vec![(int(KEY_VERSIONS), Value::Array(versions))]);
        let mut bytes = Vec::new();
        // Serializing an in-memory value into a Vec cannot fail.
        let _ = ciborium::ser::into_writer(&value, &mut bytes);
        bytes
    }

    /// Reads a payload. Unknown fields are ignored; a newer version may add some.
    ///
    /// # Errors
    ///
    /// Returns [`HelloError`] for anything malformed.
    pub fn decode(bytes: &[u8]) -> Result<Self, HelloError> {
        if bytes.len() > MAX_HELLO {
            return Err(HelloError);
        }
        let read = ciborium::de::from_reader_with_recursion_limit(bytes, MAX_CBOR_DEPTH);
        let Value::Map(pairs) = read.map_err(|_| HelloError)? else {
            return Err(HelloError);
        };
        let Ok(Value::Array(list)) = field(&pairs, KEY_VERSIONS) else {
            return Err(HelloError);
        };
        if list.is_empty() || list.len() > MAX_VERSIONS {
            return Err(HelloError);
        }
        let versions = list
            .iter()
            .map(|v| {
                uint(v)
                    .ok()
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or(HelloError)
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { versions })
    }

    /// The highest version both sides speak.
    #[must_use]
    pub fn common_version(&self, theirs: &Self) -> Option<u32> {
        common_version(&self.versions, &theirs.versions)
    }
}

/// The highest version both lists contain.
#[must_use]
pub fn common_version(ours: &[u32], theirs: &[u32]) -> Option<u32> {
    ours.iter().filter(|v| theirs.contains(v)).max().copied()
}
