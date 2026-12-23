//! The tag keys a device holds, in epochs.
//!
//! The tag key lets members recognise each other's announcements, so whoever holds it can pick out each
//! member device on any network. It therefore rotates: after every removal (a [`TagKeyRing`] whose current
//! epoch was made when other devices, or fewer, had been removed is due: each notice carries the digest of the
//! removed devices its author knew of, [`removed_digest`]), and every [`ROTATE_AFTER_MS`]. Any current
//! member may make the next epoch; when two make the same epoch at once, every device keeps the same one: the
//! one that knew of more removals, then the one with the smaller commitment. A superseded key is still
//! accepted for [`TRANSITION_MS`], so devices that have not heard of the new epoch yet are recognised and can
//! be given it.
//!
//! A received epoch may be at most one after the current one, plus one for each removal and each rotation
//! period since the current key was made (which a device that was away may have missed), and may not claim
//! more removals than the receiver knows of: no member can push the epoch counter to its end at once or win
//! every tie in advance. Each author may make at most one new epoch every [`MIN_EPOCH_INTERVAL_MS`], by this
//! device's clock, except the one a removal calls for (this device's rotation is due, and the notice names the
//! removed devices this device knows of): a member flooding new epochs cannot creep the counter towards its
//! end, while the epochs removals make are taken at once (and so are rotations made a rotation period apart,
//! which a device that was away catches up on). A ring that holds only the key received when pairing is the
//! exception: that key's epoch is not known yet, so any member's signed notice may name any epoch up to
//! [`MAX_PAIRING_EPOCH`], whether for that key or a later one (the group may have rotated since, under an
//! author removed since or longer ago than a transition, and no notice for the paired key may come any more).
//! Superseded keys made by a device that was later removed are dropped whenever the ring changes.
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
use crate::identity::{DeviceId, Identity};
use crate::membership::MAX_CLOCK_AHEAD_MS;
use crate::membership::codec::{field, fixed, int, uint};

const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// The tag key rotates when its epoch is this old.
pub const ROTATE_AFTER_MS: u64 = 30 * DAY_MS;
/// A superseded key is accepted this long after this device learned of its successor.
pub const TRANSITION_MS: u64 = 7 * DAY_MS;
/// The most epochs kept.
pub const MAX_EPOCHS: usize = 8;
/// The highest epoch the signed notice of the key received when pairing may name: far more rotations than a
/// group makes, and far from the end of the counter.
pub const MAX_PAIRING_EPOCH: u32 = u32::MAX / 2;
/// The least time, by this device's clock, between two new epochs taken from one author, unless a removal
/// calls for the second.
pub const MIN_EPOCH_INTERVAL_MS: u64 = 10 * 60 * 1000;
/// The largest stored ring.
const MAX_RING_BYTES: usize = 16 * 1024;
/// Domain separation for the digest of the removed devices.
const REMOVED_CONTEXT: &str = "supercy removed devices v1";

const KEY_EPOCH: u64 = 1;
const KEY_KEY: u64 = 2;
const KEY_CREATED: u64 = 3;
const KEY_REMOVED: u64 = 4;
const KEY_NOTICE: u64 = 5;
const KEY_RETIRED: u64 = 6;
const KEY_REMOVED_DIGEST: u64 = 7;
const KEY_RECEIVED: u64 = 8;

#[derive(Clone, PartialEq, Eq)]
struct EpochKey {
    epoch: u32,
    key: Zeroizing<[u8; 32]>,
    created_ms: u64,
    removed_count: u32,
    /// The digest of the devices removed when the key was made ([`removed_digest`]).
    removed_digest: [u8; 32],
    commitment: [u8; 32],
    /// `None` for the key received when pairing, which carries no notice.
    notice: Option<RekeyNotice>,
    /// When this device learned of a successor; `None` for the current key.
    retired_ms: Option<u64>,
    /// When this device took the key in, by its own clock.
    received_ms: u64,
}

type Rank = (u32, u32, Reverse<[u8; 32]>);

impl EpochKey {
    fn rank(&self) -> Rank {
        (self.epoch, self.removed_count, Reverse(self.commitment))
    }

    fn from_envelope(envelope: &RekeyEnvelope, now_ms: u64) -> Self {
        Self {
            epoch: envelope.notice.epoch,
            key: envelope.key.clone(),
            created_ms: envelope.notice.created_ms,
            removed_count: envelope.notice.removed_count,
            removed_digest: envelope.notice.removed_digest,
            commitment: envelope.notice.commitment,
            notice: Some(envelope.notice.clone()),
            retired_ms: None,
            received_ms: now_ms,
        }
    }

    fn author(&self) -> Option<DeviceId> {
        self.notice.as_ref().map(|notice| notice.author)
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

/// The digest of the devices `group` knows to be removed: BLAKE3 over their ids in order. Two devices that
/// know of the same removals have the same digest; a key made with another digest may have been given to a
/// device removed since.
#[must_use]
pub fn removed_digest(group: &Group) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new_derive_key(REMOVED_CONTEXT);
    for device in group.members().removed.keys() {
        hasher.update(&device.0);
    }
    *hasher.finalize().as_bytes()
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
                removed_digest: removed_digest(group),
                notice: None,
                retired_ms: None,
                received_ms: now_ms,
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

    /// Whether a new epoch is due: the devices known to be removed are not the ones known when the current
    /// key was made (a device was removed since, or a removal its author knew of is not known here), the device
    /// that made it was removed, or it is older than [`ROTATE_AFTER_MS`].
    #[must_use]
    pub fn rotation_due(&self, group: &Group, now_ms: u64) -> bool {
        let current = self.current();
        let members = group.members();
        removed_digest(group) != current.removed_digest
            || removed_count(group) > current.removed_count
            || current
                .author()
                .is_some_and(|author| members.is_removed(author))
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
            removed_digest(group),
            &key,
        );
        let envelope = RekeyEnvelope { notice, key };
        let ring = self
            .with_new(EpochKey::from_envelope(&envelope, now_ms), now_ms)
            .without_removed_authors(group);
        Ok((ring, envelope))
    }

    /// Without the superseded keys made by devices that were removed: nobody is given them again, and
    /// announcements under them are no longer recognised.
    #[must_use]
    fn without_removed_authors(self, group: &Group) -> Self {
        let members = group.members();
        Self {
            keys: self
                .keys
                .into_iter()
                .filter(|k| {
                    k.retired_ms.is_none() || !k.author().is_some_and(|a| members.is_removed(a))
                })
                .collect(),
        }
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
    /// member, the key does not match it, it is dated more than [`MAX_CLOCK_AHEAD_MS`] after `now_ms`, it
    /// names an epoch after the next one or more removals than `group` holds, or it raises the epoch less
    /// than [`MIN_EPOCH_INTERVAL_MS`] after this device took a new epoch from the same author and no removal
    /// calls for it ([`RekeyError::TooSoon`]). While the ring holds only the key received when pairing, whose
    /// epoch is not known, the notice may name any epoch up to [`MAX_PAIRING_EPOCH`].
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
        let only_unsigned = self.is_only_unsigned();
        let highest = if only_unsigned {
            // Only the key received when pairing is held, whose epoch is not known yet: the group may be any
            // number of epochs past it, and the notice for that key may never come (its author was removed,
            // or it was superseded longer than a transition ago).
            MAX_PAIRING_EPOCH
        } else {
            self.highest_next_epoch(group, now_ms)
        };
        if notice.epoch > highest || notice.removed_count > removed_count(group) {
            return Err(RekeyError::TooFarAhead);
        }
        if !only_unsigned && self.too_soon(notice, group, now_ms) {
            return Err(RekeyError::TooSoon);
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
            others
                .with_new(EpochKey::from_envelope(envelope, now_ms), now_ms)
                .without_removed_authors(group),
        ))
    }

    /// Whether the ring holds only keys without a notice: the key received when pairing or founding.
    pub(crate) fn is_only_unsigned(&self) -> bool {
        self.keys.iter().all(|k| k.notice.is_none())
    }

    /// Whether `notice` raises the epoch less than [`MIN_EPOCH_INTERVAL_MS`] after this device took another
    /// key from the same author, when nothing calls for it. A removal calls for it when this device's rotation
    /// is due because of the removed devices and the notice names exactly the ones this device knows of (once
    /// such a key is current, the next one waits again); age calls for it when it was made at least
    /// [`ROTATE_AFTER_MS`] after each of the author's keys held here (a device that was away catches up on a
    /// run of rotations at once; made-up dates cannot reach past this device's clock).
    fn too_soon(&self, notice: &RekeyNotice, group: &Group, now_ms: u64) -> bool {
        let current = self.current();
        if notice.epoch <= current.epoch {
            return false;
        }
        let known = removed_digest(group);
        if current.removed_digest != known && notice.removed_digest == known {
            return false;
        }
        let by_author: Vec<&EpochKey> = self
            .keys
            .iter()
            .filter(|k| k.author() == Some(notice.author))
            .collect();
        let recent = by_author
            .iter()
            .any(|k| now_ms < k.received_ms.saturating_add(MIN_EPOCH_INTERVAL_MS));
        let aged = by_author
            .iter()
            .all(|k| notice.created_ms >= k.created_ms.saturating_add(ROTATE_AFTER_MS));
        recent && !aged
    }

    /// The highest epoch a member can have made by `now_ms`: one more than the current epoch, plus one for
    /// every removal and every [`ROTATE_AFTER_MS`] since the current key was made, which a device that was
    /// away may have missed.
    fn highest_next_epoch(&self, group: &Group, now_ms: u64) -> u32 {
        let current = self.current();
        let removals = removed_count(group).saturating_sub(current.removed_count);
        let periods = now_ms.saturating_sub(current.created_ms) / ROTATE_AFTER_MS;
        current
            .epoch
            .saturating_add(1)
            .saturating_add(removals)
            .saturating_add(u32::try_from(periods).unwrap_or(u32::MAX))
    }

    /// The ring with every envelope of `envelopes` it accepts added; `None` when nothing changed. The key
    /// received when pairing is matched first, then the others go from the lowest epoch up, so a run of
    /// epochs is taken one after the other. A ring that holds only the key received when pairing, which none
    /// of `envelopes` names, takes the highest epoch first: the run that led up to it may no longer be
    /// complete, and the lower epochs then become superseded keys. Refused envelopes are logged and skipped.
    #[must_use]
    pub fn accepting_all(
        &self,
        envelopes: &[RekeyEnvelope],
        group: &Group,
        now_ms: u64,
    ) -> Option<Self> {
        let unsigned: Vec<[u8; 32]> = self
            .keys
            .iter()
            .filter(|k| k.notice.is_none())
            .map(|k| k.commitment)
            .collect();
        let highest_first = self.is_only_unsigned()
            && !envelopes
                .iter()
                .any(|e| unsigned.contains(&e.notice.commitment));
        let mut ordered: Vec<&RekeyEnvelope> = envelopes.iter().collect();
        ordered.sort_by_key(|e| {
            let epoch = if highest_first {
                u32::MAX - e.notice.epoch
            } else {
                e.notice.epoch
            };
            (!unsigned.contains(&e.notice.commitment), epoch)
        });
        let mut ring: Option<Self> = None;
        for envelope in ordered {
            let current = ring.as_ref().unwrap_or(self);
            match current.accepting(envelope, group, now_ms) {
                Ok(Some(next)) => ring = Some(next),
                Ok(None) => {}
                Err(error) => tracing::warn!(%error, "dropped a tag key"),
            }
        }
        ring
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

    /// The ring with its current key moved to the last epoch, for tests of an exhausted counter.
    #[cfg(test)]
    pub(crate) fn at_last_epoch(self) -> Self {
        Self {
            keys: self
                .keys
                .into_iter()
                .map(|k| EpochKey {
                    epoch: u32::MAX,
                    ..k
                })
                .collect(),
        }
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
        (
            int(KEY_REMOVED_DIGEST),
            Value::Bytes(key.removed_digest.to_vec()),
        ),
        (int(KEY_RECEIVED), int(key.received_ms)),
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
        removed_digest: fixed(field(pairs, KEY_REMOVED_DIGEST).ok()?).ok()?,
        notice,
        retired_ms,
        received_ms: uint(field(pairs, KEY_RECEIVED).ok()?).ok()?,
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
