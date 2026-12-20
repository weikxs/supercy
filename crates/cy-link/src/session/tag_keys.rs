//! The tag keys a device holds, in epochs.
//!
//! The tag key lets members recognise each other's announcements, so whoever holds it can pick out each
//! member device on any network. It therefore rotates: after every removal (a [`TagKeyRing`] whose current
//! epoch was made when fewer devices had been removed is due), and every [`ROTATE_AFTER_MS`]. Any current
//! member may make the next epoch; when two make the same epoch at once, every device keeps the same one: the
//! one that knew of more removals, then the one with the smaller commitment. A superseded key is still
//! accepted for [`TRANSITION_MS`], so devices that have not heard of the new epoch yet are recognised and can
//! be given it.
//!
//! A device starts from the group's tag key as received when pairing ([`TagKeyRing::from_group`]); the
//! layer above should hand new devices the current key by putting it in the group before a pairing window
//! opens ([`crate::Group::with_tag_key`]).

use std::cmp::Reverse;
use std::fmt;

use ciborium::Value;
use zeroize::Zeroizing;

use super::SyncError;
use super::rekey::{RekeyEnvelope, RekeyError, RekeyNotice, commitment};
use crate::channel::message::wipe;
use crate::group::Group;
use crate::identity::Identity;
use crate::membership::MAX_CLOCK_AHEAD_MS;
use crate::membership::codec::{field, fixed, int, uint};

const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// The tag key rotates when its epoch is this old.
pub const ROTATE_AFTER_MS: u64 = 30 * DAY_MS;
/// A superseded key is accepted this long after this device learned of its successor.
pub const TRANSITION_MS: u64 = 7 * DAY_MS;
/// The most epochs kept.
pub const MAX_EPOCHS: usize = 8;
/// The largest stored ring.
const MAX_RING_BYTES: usize = 16 * 1024;

const KEY_EPOCH: u64 = 1;
const KEY_KEY: u64 = 2;
const KEY_CREATED: u64 = 3;
const KEY_REMOVED: u64 = 4;
const KEY_NOTICE: u64 = 5;
const KEY_RETIRED: u64 = 6;

#[derive(Clone, PartialEq, Eq)]
struct EpochKey {
    epoch: u32,
    key: Zeroizing<[u8; 32]>,
    created_ms: u64,
    removed_count: u32,
    commitment: [u8; 32],
    /// `None` for the key received when pairing, which carries no notice.
    notice: Option<RekeyNotice>,
    /// When this device learned of a successor; `None` for the current key.
    retired_ms: Option<u64>,
}

type Rank = (u32, u32, Reverse<[u8; 32]>);

impl EpochKey {
    fn rank(&self) -> Rank {
        (self.epoch, self.removed_count, Reverse(self.commitment))
    }

    fn from_envelope(envelope: &RekeyEnvelope) -> Self {
        Self {
            epoch: envelope.notice.epoch,
            key: envelope.key.clone(),
            created_ms: envelope.notice.created_ms,
            removed_count: envelope.notice.removed_count,
            commitment: envelope.notice.commitment,
            notice: Some(envelope.notice.clone()),
            retired_ms: None,
        }
    }

    fn is_accepted(&self, now_ms: u64) -> bool {
        self.retired_ms
            .is_none_or(|retired| now_ms < retired.saturating_add(TRANSITION_MS))
    }
}

/// The tag keys of this device: the current epoch and the superseded ones still accepted. A value: every
/// change returns a new ring, which the layer above stores (it holds keys, so in the system keystore or
/// encrypted).
#[derive(Clone, PartialEq, Eq)]
pub struct TagKeyRing {
    keys: Vec<EpochKey>,
}

impl fmt::Debug for TagKeyRing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TagKeyRing")
            .field("epoch", &self.current_epoch())
            .field("keys", &self.keys.len())
            .finish()
    }
}

fn removed_count(group: &Group) -> u32 {
    u32::try_from(group.members().removed.len()).unwrap_or(u32::MAX)
}

impl TagKeyRing {
    /// The ring of a device that has only the group's tag key, as received when pairing or founding, taken
    /// as made at `now_ms`.
    #[must_use]
    pub fn from_group(group: &Group, now_ms: u64) -> Self {
        let key = Zeroizing::new(*group.tag_key());
        Self {
            keys: vec![EpochKey {
                epoch: 0,
                commitment: commitment(&key),
                key,
                created_ms: now_ms,
                removed_count: removed_count(group),
                notice: None,
                retired_ms: None,
            }],
        }
    }

    fn current(&self) -> &EpochKey {
        // The ring is never empty: every constructor and change keeps a current key.
        let index = self
            .keys
            .iter()
            .enumerate()
            .filter(|(_, k)| k.retired_ms.is_none())
            .max_by_key(|(_, k)| k.rank())
            .map_or(0, |(index, _)| index);
        &self.keys[index]
    }

    /// The current epoch's number.
    #[must_use]
    pub fn current_epoch(&self) -> u32 {
        self.current().epoch
    }

    /// The current key, which this device announces with. Never log it.
    #[must_use]
    pub fn current_key(&self) -> &[u8; 32] {
        &self.current().key
    }

    /// The keys accepted at `now_ms`, the current one first.
    #[must_use]
    pub fn accepted_keys(&self, now_ms: u64) -> Vec<&[u8; 32]> {
        let current = self.current();
        let mut keys = vec![&*current.key];
        keys.extend(
            self.keys
                .iter()
                .filter(|k| k.retired_ms.is_some() && k.is_accepted(now_ms))
                .map(|k| &*k.key),
        );
        keys
    }

    /// Whether a new epoch is due: a device was removed since the current key was made, or it is older than
    /// [`ROTATE_AFTER_MS`].
    #[must_use]
    pub fn rotation_due(&self, group: &Group, now_ms: u64) -> bool {
        let current = self.current();
        removed_count(group) > current.removed_count
            || now_ms.saturating_sub(current.created_ms) >= ROTATE_AFTER_MS
    }

    /// The ring with a new random key as the next epoch, made by `me`, and the envelope to send to every
    /// current member.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::Random`] or [`SyncError::Exhausted`].
    pub fn rotated(
        &self,
        me: &Identity,
        group: &Group,
        now_ms: u64,
    ) -> Result<(Self, RekeyEnvelope), SyncError> {
        let epoch = self
            .current_epoch()
            .checked_add(1)
            .ok_or(SyncError::Exhausted)?;
        let mut key = Zeroizing::new([0u8; 32]);
        getrandom::fill(key.as_mut()).map_err(|_| SyncError::Random)?;
        let notice = RekeyNotice::sign(
            me,
            group.group_id(),
            epoch,
            now_ms,
            removed_count(group),
            &key,
        );
        let envelope = RekeyEnvelope { notice, key };
        Ok((
            self.with_new(EpochKey::from_envelope(&envelope), now_ms),
            envelope,
        ))
    }

    /// The signed epochs still accepted at `now_ms`, to send to a member.
    #[must_use]
    pub fn envelopes(&self, now_ms: u64) -> Vec<RekeyEnvelope> {
        self.keys
            .iter()
            .filter(|k| k.is_accepted(now_ms))
            .filter_map(|k| {
                k.notice.as_ref().map(|notice| RekeyEnvelope {
                    notice: notice.clone(),
                    key: k.key.clone(),
                })
            })
            .collect()
    }

    /// The ring with a received envelope added; `Ok(None)` when it was known already.
    ///
    /// # Errors
    ///
    /// Returns [`RekeyError`] when the notice is not signed for this group, its author is not a current
    /// member, the key does not match it, or it is dated more than [`MAX_CLOCK_AHEAD_MS`] after `now_ms`.
    pub fn accepting(
        &self,
        envelope: &RekeyEnvelope,
        group: &Group,
        now_ms: u64,
    ) -> Result<Option<Self>, RekeyError> {
        let notice = &envelope.notice;
        if !notice.verify(group.group_id()) {
            return Err(RekeyError::BadSignature);
        }
        if !group.members().is_member(notice.author) {
            return Err(RekeyError::NotAMember);
        }
        if commitment(&envelope.key) != notice.commitment {
            return Err(RekeyError::BadCommitment);
        }
        if notice.created_ms > now_ms.saturating_add(MAX_CLOCK_AHEAD_MS) {
            return Err(RekeyError::FromTheFuture);
        }
        let known = self.keys.iter().find(|k| k.commitment == notice.commitment);
        if known.is_some_and(|k| k.notice.is_some()) {
            return Ok(None);
        }
        // A key received unsigned when pairing is replaced by its signed notice, which names its epoch.
        let others = Self {
            keys: self
                .keys
                .iter()
                .filter(|k| k.commitment != notice.commitment)
                .cloned()
                .collect(),
        };
        Ok(Some(
            others.with_new(EpochKey::from_envelope(envelope), now_ms),
        ))
    }

    /// The ring with `entry` added: the current key when it ranks above it, else a superseded one.
    #[must_use]
    fn with_new(&self, entry: EpochKey, now_ms: u64) -> Self {
        let current_rank = self
            .keys
            .iter()
            .filter(|k| k.retired_ms.is_none())
            .map(EpochKey::rank)
            .max();
        let becomes_current = current_rank.is_none_or(|rank| entry.rank() > rank);
        let mut keys: Vec<EpochKey> = self
            .keys
            .iter()
            .map(|k| match k.retired_ms {
                None if becomes_current => EpochKey {
                    retired_ms: Some(now_ms),
                    ..k.clone()
                },
                _ => k.clone(),
            })
            .collect();
        keys.push(EpochKey {
            retired_ms: (!becomes_current).then_some(now_ms),
            ..entry
        });
        Self { keys }.pruned(now_ms)
    }

    /// Without superseded keys past their transition, and at most [`MAX_EPOCHS`] keys.
    #[must_use]
    fn pruned(self, now_ms: u64) -> Self {
        let mut keys: Vec<EpochKey> = self
            .keys
            .into_iter()
            .filter(|k| k.is_accepted(now_ms))
            .collect();
        keys.sort_by_key(|k| Reverse(k.rank()));
        keys.truncate(MAX_EPOCHS);
        Self { keys }
    }

    /// The ring as stored. It holds keys, so it is wiped from memory when dropped.
    #[must_use]
    pub fn to_bytes(&self) -> Zeroizing<Vec<u8>> {
        let mut value = Value::Array(self.keys.iter().map(key_to_value).collect());
        let mut bytes = Zeroizing::new(Vec::new());
        // Serializing an in-memory value into a Vec cannot fail.
        let _ = ciborium::ser::into_writer(&value, &mut *bytes);
        wipe(&mut value);
        bytes
    }

    /// Reads a ring written by [`Self::to_bytes`].
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::Damaged`] for anything malformed, too large, or without a current key.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, SyncError> {
        if bytes.len() > MAX_RING_BYTES {
            return Err(SyncError::Damaged);
        }
        let mut value: Value = ciborium::de::from_reader(bytes).map_err(|_| SyncError::Damaged)?;
        let ring = decode(&value);
        wipe(&mut value);
        ring.ok_or(SyncError::Damaged)
    }
}

fn key_to_value(key: &EpochKey) -> Value {
    let optional = |v: Option<Value>| v.unwrap_or(Value::Null);
    Value::Map(vec![
        (int(KEY_EPOCH), int(u64::from(key.epoch))),
        (int(KEY_KEY), Value::Bytes(key.key.to_vec())),
        (int(KEY_CREATED), int(key.created_ms)),
        (int(KEY_REMOVED), int(u64::from(key.removed_count))),
        (
            int(KEY_NOTICE),
            optional(key.notice.as_ref().map(|n| Value::Map(n.to_pairs()))),
        ),
        (int(KEY_RETIRED), optional(key.retired_ms.map(int))),
    ])
}

fn key_from_value(value: &Value) -> Option<EpochKey> {
    let Value::Map(pairs) = value else {
        return None;
    };
    let key: [u8; 32] = fixed(field(pairs, KEY_KEY).ok()?).ok()?;
    let notice = match field(pairs, KEY_NOTICE).ok()? {
        Value::Null => None,
        Value::Map(notice) => Some(RekeyNotice::from_pairs(notice)?),
        _ => return None,
    };
    let retired_ms = match field(pairs, KEY_RETIRED).ok()? {
        Value::Null => None,
        other => Some(uint(other).ok()?),
    };
    Some(EpochKey {
        epoch: u32::try_from(uint(field(pairs, KEY_EPOCH).ok()?).ok()?).ok()?,
        commitment: commitment(&key),
        key: Zeroizing::new(key),
        created_ms: uint(field(pairs, KEY_CREATED).ok()?).ok()?,
        removed_count: u32::try_from(uint(field(pairs, KEY_REMOVED).ok()?).ok()?).ok()?,
        notice,
        retired_ms,
    })
}

fn decode(value: &Value) -> Option<TagKeyRing> {
    let Value::Array(items) = value else {
        return None;
    };
    if items.len() > MAX_EPOCHS {
        return None;
    }
    let keys: Vec<EpochKey> = items.iter().map(key_from_value).collect::<Option<_>>()?;
    keys.iter()
        .any(|k| k.retired_ms.is_none())
        .then_some(TagKeyRing { keys })
}

#[cfg(test)]
mod tests;
