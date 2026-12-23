//! The signed notice of a new tag key epoch, and the envelope that carries the key inside a session.
//!
//! A [`RekeyNotice`] is a member-level event: signed with the author's `DS`, it names the group, the epoch,
//! when the key was made, how many devices had been removed then and which ones (a digest), and a commitment
//! to the key (a keyed hash that reveals nothing about it). The key itself is never part of the group's public event log: it travels
//! in a [`RekeyEnvelope`] only inside sessions, which are encrypted to each member.

use std::fmt;

use ciborium::Value;
use zeroize::Zeroizing;

use crate::group::GroupId;
use crate::identity::{DeviceId, Identity, verify};
use crate::membership::codec::{field, fixed, int, uint};

/// Domain separation for notice signatures.
const REKEY_CONTEXT: &[u8] = b"supercy rekey v1";
/// What the commitment hashes under the key.
const COMMIT_CONTEXT: &[u8] = b"supercy tag key commitment v1";

const KEY_EPOCH: u64 = 1;
const KEY_AUTHOR: u64 = 2;
const KEY_CREATED: u64 = 3;
const KEY_REMOVED: u64 = 4;
const KEY_COMMITMENT: u64 = 5;
const KEY_SIGNATURE: u64 = 6;
const KEY_KEY: u64 = 7;
const KEY_REMOVED_DIGEST: u64 = 8;

/// Why a received envelope was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RekeyError {
    /// The signature does not match.
    #[error("the key notice has an invalid signature")]
    BadSignature,
    /// The author is not a current member.
    #[error("the key notice comes from a device that is not a member")]
    NotAMember,
    /// The key does not match the notice.
    #[error("the key does not match its notice")]
    BadCommitment,
    /// Made too far in the future.
    #[error("the key notice is dated in the future")]
    FromTheFuture,
    /// Its epoch skips ahead of the next one, or it claims more removals than this device knows of.
    #[error("the key notice claims an epoch or removals this device cannot have reached")]
    TooFarAhead,
    /// Its author made another new epoch too recently, and no removal calls for this one.
    #[error("the key notice comes too soon after the author's last new epoch")]
    TooSoon,
}

/// A commitment to `key`: BLAKE3 keyed with it over a fixed text.
#[must_use]
pub fn commitment(key: &[u8; 32]) -> [u8; 32] {
    *blake3::keyed_hash(key, COMMIT_CONTEXT).as_bytes()
}

/// The signed notice of an epoch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RekeyNotice {
    /// The epoch number.
    pub epoch: u32,
    /// The member that made the key.
    pub author: DeviceId,
    /// When, by the author's clock, in Unix milliseconds.
    pub created_ms: u64,
    /// How many devices the author knew to be removed then.
    pub removed_count: u32,
    /// The digest of the devices the author knew to be removed then
    /// ([`crate::session::tag_keys::removed_digest`]).
    pub removed_digest: [u8; 32],
    /// [`commitment`] of the key.
    pub commitment: [u8; 32],
    /// The author's signature.
    pub signature: [u8; 64],
}

impl RekeyNotice {
    /// Signs the notice of `key` as `author`.
    #[must_use]
    pub fn sign(
        author: &Identity,
        group_id: &GroupId,
        epoch: u32,
        created_ms: u64,
        removed_count: u32,
        removed_digest: [u8; 32],
        key: &[u8; 32],
    ) -> Self {
        let unsigned = Self {
            epoch,
            author: author.device_id(),
            created_ms,
            removed_count,
            removed_digest,
            commitment: commitment(key),
            signature: [0; 64],
        };
        let signature = author.sign(&unsigned.message(group_id));
        Self {
            signature,
            ..unsigned
        }
    }

    /// Whether the author signed this notice for `group_id`.
    #[must_use]
    pub fn verify(&self, group_id: &GroupId) -> bool {
        verify(self.author, &self.message(group_id), &self.signature)
    }

    fn message(&self, group_id: &GroupId) -> Vec<u8> {
        [
            REKEY_CONTEXT,
            group_id,
            &self.author.0,
            &self.epoch.to_be_bytes(),
            &self.created_ms.to_be_bytes(),
            &self.removed_count.to_be_bytes(),
            &self.removed_digest,
            &self.commitment,
        ]
        .concat()
    }

    pub(crate) fn to_pairs(&self) -> Vec<(Value, Value)> {
        vec![
            (int(KEY_EPOCH), int(u64::from(self.epoch))),
            (int(KEY_AUTHOR), Value::Bytes(self.author.0.to_vec())),
            (int(KEY_CREATED), int(self.created_ms)),
            (int(KEY_REMOVED), int(u64::from(self.removed_count))),
            (int(KEY_COMMITMENT), Value::Bytes(self.commitment.to_vec())),
            (int(KEY_SIGNATURE), Value::Bytes(self.signature.to_vec())),
            (
                int(KEY_REMOVED_DIGEST),
                Value::Bytes(self.removed_digest.to_vec()),
            ),
        ]
    }

    pub(crate) fn from_pairs(pairs: &[(Value, Value)]) -> Option<Self> {
        Some(Self {
            epoch: u32::try_from(uint(field(pairs, KEY_EPOCH).ok()?).ok()?).ok()?,
            author: DeviceId(fixed(field(pairs, KEY_AUTHOR).ok()?).ok()?),
            created_ms: uint(field(pairs, KEY_CREATED).ok()?).ok()?,
            removed_count: u32::try_from(uint(field(pairs, KEY_REMOVED).ok()?).ok()?).ok()?,
            removed_digest: fixed(field(pairs, KEY_REMOVED_DIGEST).ok()?).ok()?,
            commitment: fixed(field(pairs, KEY_COMMITMENT).ok()?).ok()?,
            signature: fixed(field(pairs, KEY_SIGNATURE).ok()?).ok()?,
        })
    }
}

/// A notice with its key, sent only inside a session to a current member.
#[derive(Clone, PartialEq, Eq)]
pub struct RekeyEnvelope {
    /// The signed notice.
    pub notice: RekeyNotice,
    /// The key. Never log it.
    pub key: Zeroizing<[u8; 32]>,
}

impl fmt::Debug for RekeyEnvelope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RekeyEnvelope")
            .field("notice", &self.notice)
            .finish_non_exhaustive()
    }
}

impl RekeyEnvelope {
    pub(crate) fn to_value(&self) -> Value {
        let mut pairs = self.notice.to_pairs();
        pairs.push((int(KEY_KEY), Value::Bytes(self.key.to_vec())));
        Value::Map(pairs)
    }

    pub(crate) fn from_value(value: &Value) -> Option<Self> {
        let Value::Map(pairs) = value else {
            return None;
        };
        let key: [u8; 32] = fixed(field(pairs, KEY_KEY).ok()?).ok()?;
        Some(Self {
            notice: RekeyNotice::from_pairs(pairs)?,
            key: Zeroizing::new(key),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{RekeyEnvelope, RekeyNotice, commitment};
    use crate::group::Group;
    use crate::membership::Platform;

    #[test]
    fn a_notice_is_signed_for_one_group_and_hides_its_key() {
        let (group, me) = Group::found(Platform::Linux, "Demo-PC", 60_000).unwrap();
        let (other, _) = Group::found(Platform::Linux, "Demo-PC", 60_000).unwrap();
        let key = [7u8; 32];

        let notice = RekeyNotice::sign(&me, group.group_id(), 3, 90_000, 1, [2; 32], &key);

        assert!(notice.verify(group.group_id()));
        assert!(!notice.verify(other.group_id()));
        assert_eq!(notice.commitment, commitment(&key));
        assert_ne!(notice.commitment, key);
        let forged = RekeyNotice {
            epoch: 4,
            ..notice.clone()
        };
        assert!(!forged.verify(group.group_id()));
        let other_removals = RekeyNotice {
            removed_digest: [3; 32],
            ..notice.clone()
        };
        assert!(
            !other_removals.verify(group.group_id()),
            "the digest is signed"
        );
        let envelope = RekeyEnvelope {
            notice,
            key: zeroize::Zeroizing::new(key),
        };
        assert_eq!(
            RekeyEnvelope::from_value(&envelope.to_value()),
            Some(envelope.clone())
        );
        assert!(!format!("{envelope:?}").contains("[7, 7"));
        assert_eq!(RekeyEnvelope::from_value(&ciborium::Value::Null), None);
    }
}
