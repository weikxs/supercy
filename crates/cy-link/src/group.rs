//! A group of paired devices: founding it, admitting, removing, confirming and renaming devices, and
//! storing it.
//!
//! A [`Group`] is a value: every change returns a new group, which the layer above stores and announces
//! through [`crate::MembershipListener`]. The founder is pinned when the group is created and travels with
//! it, so no later event can found the group again.

use std::fmt;

use ciborium::Value;
use cy_model::{Hlc, HlcClock};
use zeroize::{Zeroize, Zeroizing};

use crate::identity::{DeviceId, Identity, NewDevice, device_tag, short_fingerprint};
use crate::membership::codec::{event_from_value, event_to_value, field, fixed, int};
use crate::membership::{
    DecodeError, MemberEvent, MemberKind, Membership, Newcomer, Platform, TooManyEvents, appended,
    membership, merge_events, sign_event,
};

/// A group's random id.
pub type GroupId = [u8; 16];
/// The longest device name, in characters.
pub const NAME_MAX_CHARS: usize = 32;
/// The largest stored or received group.
pub const MAX_GROUP_BYTES: usize = 1024 * 1024;
/// The most events a group may hold.
pub const MAX_EVENTS: usize = crate::membership::MAX_EVENTS;

const KEY_GROUP_ID: u64 = 1;
const KEY_FOUNDER: u64 = 2;
const KEY_TAG_KEY: u64 = 3;
const KEY_EVENTS: u64 = 4;

/// Why a group step was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum GroupError {
    /// The group has the most devices allowed (`GROUP_FULL`).
    #[error("the group already has the most devices allowed; remove one first")]
    Full,
    /// The device is already in the group (`ALREADY_MEMBER`).
    #[error("the device is already in the group")]
    AlreadyMember,
    /// The device was removed (`REMOVED`); it must pair again with a new identity.
    #[error("the device was removed from the group; it must pair again as a new device")]
    Removed,
    /// The certificate does not bind the key the device presented, or its consent does not name this
    /// device as the one admitting it.
    #[error("the device's certificate or consent does not match")]
    BadCertificate,
    /// No random bytes.
    #[error("the system random number generator is unavailable")]
    Random,
    /// The device is not in the group, or not in the state the step needs.
    #[error("the device is not in the group")]
    NotAMember,
    /// The name breaks the rules.
    #[error(
        "the name must have 1 to 32 characters, without surrounding spaces or control characters"
    )]
    BadName,
    /// Stored or received group data could not be read.
    #[error("the group data is damaged")]
    Damaged,
    /// The group would hold more membership events than allowed (`TOO_LARGE`).
    #[error("the group has too many membership events")]
    TooLarge,
}

impl From<DecodeError> for GroupError {
    fn from(_: DecodeError) -> Self {
        Self::Damaged
    }
}

impl From<TooManyEvents> for GroupError {
    fn from(_: TooManyEvents) -> Self {
        Self::TooLarge
    }
}

/// 1–32 characters, no surrounding spaces, no control characters and no bidirectional formatting
/// characters (which could make a name show as another).
#[must_use]
pub fn is_valid_device_name(name: &str) -> bool {
    let count = name.chars().count();
    (1..=NAME_MAX_CHARS).contains(&count)
        && name.trim() == name
        && !name.chars().any(|c| c.is_control() || is_bidi_control(c))
}

/// The characters that change the direction text is shown in.
const fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// The devices that pair with each other.
#[derive(Clone, PartialEq)]
pub struct Group {
    id: GroupId,
    founder: DeviceId,
    tag_key: Zeroizing<[u8; 32]>,
    events: Vec<MemberEvent>,
}

impl fmt::Debug for Group {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Group")
            .field("founder", &short_fingerprint(self.founder))
            .field("events", &self.events.len())
            .finish_non_exhaustive()
    }
}

impl Group {
    /// Creates a group with a new identity for this device as its founder, named `name`.
    ///
    /// # Errors
    ///
    /// Returns [`GroupError::BadName`] or [`GroupError::Random`].
    pub fn found(
        platform: Platform,
        name: &str,
        now_ms: u64,
    ) -> Result<(Self, Identity), GroupError> {
        if !is_valid_device_name(name) {
            return Err(GroupError::BadName);
        }
        let mut group_id = [0u8; 16];
        let mut tag_key = Zeroizing::new([0u8; 32]);
        let mut nonce = [0u8; 32];
        getrandom::fill(&mut group_id).map_err(|_| GroupError::Random)?;
        getrandom::fill(tag_key.as_mut()).map_err(|_| GroupError::Random)?;
        getrandom::fill(&mut nonce).map_err(|_| GroupError::Random)?;
        let identity = NewDevice::generate()
            .map_err(|_| GroupError::Random)?
            .into_identity(&group_id);
        let me = identity.device_id();
        let empty = Self {
            id: group_id,
            founder: me,
            tag_key,
            events: Vec::new(),
        };
        // The founder admits itself: its consent names itself.
        let join = Newcomer::consenting(&identity, &group_id, me, nonce, platform).join();
        let founded = empty.signed(&identity, join, now_ms)?;
        let rename = MemberKind::Rename {
            device: me,
            name: name.to_owned(),
        };
        Ok((founded.signed(&identity, rename, now_ms)?, identity))
    }

    /// The group's id.
    #[must_use]
    pub fn group_id(&self) -> &GroupId {
        &self.id
    }

    /// The device that created the group.
    #[must_use]
    pub fn founder(&self) -> DeviceId {
        self.founder
    }

    /// The key members use to recognise the group's announcements. Never log it.
    #[must_use]
    pub fn tag_key(&self) -> &[u8; 32] {
        &self.tag_key
    }

    /// The group with `tag_key` as the key handed to devices that pair from now on. Sync rotates the tag key
    /// ([`crate::session::TagKeyRing`]); the layer above puts the current one here before a pairing window
    /// opens, so a new device starts in the current epoch.
    #[must_use]
    pub fn with_tag_key(&self, tag_key: &[u8; 32]) -> Self {
        Self {
            tag_key: Zeroizing::new(*tag_key),
            ..self.clone()
        }
    }

    /// Every membership event known here.
    #[must_use]
    pub fn events(&self) -> &[MemberEvent] {
        &self.events
    }

    /// The member table.
    #[must_use]
    pub fn members(&self) -> Membership {
        membership(self.founder, &self.events)
    }

    /// The group with `theirs` merged in: valid new events are added, invalid ones and ones stamped too far
    /// after `now_ms` are dropped, and the result is bounded ([`merge_events`]).
    ///
    /// # Errors
    ///
    /// Returns [`GroupError::TooLarge`] when the result would hold more events than allowed; nothing should
    /// be stored then.
    pub fn merged(&self, theirs: &[MemberEvent], now_ms: u64) -> Result<Self, GroupError> {
        Ok(Self {
            events: merge_events(&self.id, self.founder, &self.events, theirs, now_ms)?,
            ..self.clone()
        })
    }

    /// Signs the join of `newcomer`, which presented its exchange key with a certificate for this group and
    /// its consent to be admitted by `me`. `me` must be a current member.
    ///
    /// # Errors
    ///
    /// Returns [`GroupError`]; [`GroupError::BadCertificate`] when the certificate or the consent does not
    /// match.
    pub fn admit(
        &self,
        me: &Identity,
        newcomer: &Newcomer,
        now_ms: u64,
    ) -> Result<Self, GroupError> {
        let device = newcomer.device;
        let members = self.members();
        if !members.is_member(me.device_id()) {
            return Err(GroupError::NotAMember);
        }
        if members.is_removed(device) {
            return Err(GroupError::Removed);
        }
        if members.is_member(device) || members.is_quarantined(device) {
            return Err(GroupError::AlreadyMember);
        }
        if members.is_full() {
            return Err(GroupError::Full);
        }
        if !newcomer.is_valid(&self.id, me.device_id()) {
            return Err(GroupError::BadCertificate);
        }
        self.signed(me, newcomer.join(), now_ms)
    }

    /// Signs the permanent removal of `device`, which may be this device itself. `me` must be in the group
    /// (a member or quarantined).
    ///
    /// # Errors
    ///
    /// Returns [`GroupError::Removed`], [`GroupError::NotAMember`] or, only when the room kept for removals
    /// is used up, [`GroupError::TooLarge`].
    pub fn remove(&self, me: &Identity, device: DeviceId, now_ms: u64) -> Result<Self, GroupError> {
        let members = self.members();
        if !in_group(&members, me.device_id()) {
            return Err(GroupError::NotAMember);
        }
        if members.is_removed(device) {
            return Err(GroupError::Removed);
        }
        let Some(target) = members
            .members
            .get(&device)
            .or_else(|| members.quarantined.get(&device))
        else {
            return Err(GroupError::NotAMember);
        };
        let removal = MemberKind::Remove {
            device,
            join: target.join,
        };
        tracing::info!("signed a member removal");
        self.signed(me, removal, now_ms)
    }

    /// Vouches for a quarantined `device`. `me` must be a current member.
    ///
    /// # Errors
    ///
    /// Returns [`GroupError::NotAMember`] when `me` is not a member or `device` is not quarantined.
    pub fn confirm(
        &self,
        me: &Identity,
        device: DeviceId,
        now_ms: u64,
    ) -> Result<Self, GroupError> {
        let members = self.members();
        if !members.is_member(me.device_id()) || !members.is_quarantined(device) {
            return Err(GroupError::NotAMember);
        }
        self.signed(me, MemberKind::Confirm { device }, now_ms)
    }

    /// Renames this device.
    ///
    /// # Errors
    ///
    /// Returns [`GroupError::BadName`] or [`GroupError::NotAMember`].
    pub fn rename(&self, me: &Identity, name: &str, now_ms: u64) -> Result<Self, GroupError> {
        if !is_valid_device_name(name) {
            return Err(GroupError::BadName);
        }
        if !in_group(&self.members(), me.device_id()) {
            return Err(GroupError::NotAMember);
        }
        let rename = MemberKind::Rename {
            device: me.device_id(),
            name: name.to_owned(),
        };
        self.signed(me, rename, now_ms)
    }

    /// The group as stored. It holds the tag key, so it is wiped from memory when dropped.
    #[must_use]
    pub fn to_bytes(&self) -> Zeroizing<Vec<u8>> {
        let mut value = Value::Map(vec![
            (int(KEY_GROUP_ID), Value::Bytes(self.id.to_vec())),
            (int(KEY_FOUNDER), Value::Bytes(self.founder.0.to_vec())),
            (int(KEY_TAG_KEY), Value::Bytes(self.tag_key.to_vec())),
            (
                int(KEY_EVENTS),
                Value::Array(self.events.iter().map(event_to_value).collect()),
            ),
        ]);
        let mut bytes = Zeroizing::new(Vec::new());
        // Serializing an in-memory value into a Vec cannot fail.
        let _ = ciborium::ser::into_writer(&value, &mut *bytes);
        wipe(&mut value);
        bytes
    }

    /// Reads a group written by [`Self::to_bytes`]. Its events are not checked here: a group received from
    /// another device goes through [`Self::merged`] onto an empty copy (see [`Self::received`]).
    ///
    /// # Errors
    ///
    /// Returns [`GroupError::Damaged`] for anything malformed or too large.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, GroupError> {
        if bytes.len() > MAX_GROUP_BYTES {
            return Err(GroupError::Damaged);
        }
        let mut value: Value = ciborium::de::from_reader(bytes).map_err(|_| GroupError::Damaged)?;
        let group = decode(&value);
        wipe(&mut value);
        group
    }

    /// A group received from another device: only its events with valid signatures and stamps no further
    /// than the allowed skew after `now_ms` are kept.
    ///
    /// # Errors
    ///
    /// Returns [`GroupError::TooLarge`] when it holds more events than allowed.
    pub fn received(&self, now_ms: u64) -> Result<Self, GroupError> {
        Self {
            events: Vec::new(),
            ..self.clone()
        }
        .merged(&self.events, now_ms)
    }

    /// The group with one more event signed by `me`, stamped after every event already known, so that a
    /// group is never stored that could not be read back, sent or paired with.
    fn signed(&self, me: &Identity, kind: MemberKind, now_ms: u64) -> Result<Self, GroupError> {
        let stamp = self.next_stamp(me.device_id(), now_ms);
        let event = sign_event(me, &self.id, kind, stamp);
        Ok(Self {
            events: appended(self.founder, &self.events, &event)?,
            ..self.clone()
        })
    }

    /// A stamp for `device` later than every event in the group.
    fn next_stamp(&self, device: DeviceId, now_ms: u64) -> Hlc {
        let tag = device_tag(device);
        let clock = self.events.iter().map(|e| e.stamp).max().map_or_else(
            || HlcClock::new(tag),
            |latest| HlcClock::resume(Hlc::new(latest.wall_ms(), latest.counter(), tag)),
        );
        clock.tick(now_ms).1
    }
}

fn in_group(members: &Membership, device: DeviceId) -> bool {
    members.is_member(device) || members.is_quarantined(device)
}

fn decode(value: &Value) -> Result<Group, GroupError> {
    let Value::Map(pairs) = value else {
        return Err(GroupError::Damaged);
    };
    let Value::Array(events) = field(pairs, KEY_EVENTS)? else {
        return Err(GroupError::Damaged);
    };
    if events.len() > MAX_EVENTS {
        return Err(GroupError::Damaged);
    }
    Ok(Group {
        id: fixed(field(pairs, KEY_GROUP_ID)?)?,
        founder: DeviceId(fixed(field(pairs, KEY_FOUNDER)?)?),
        tag_key: Zeroizing::new(fixed(field(pairs, KEY_TAG_KEY)?)?),
        events: events
            .iter()
            .map(|e| event_from_value(e.clone()))
            .collect::<Result<_, _>>()?,
    })
}

/// Overwrites byte strings in a value that held a key.
fn wipe(value: &mut Value) {
    match value {
        Value::Bytes(bytes) => bytes.zeroize(),
        Value::Array(items) => items.iter_mut().for_each(wipe),
        Value::Map(pairs) => pairs.iter_mut().for_each(|(k, v)| {
            wipe(k);
            wipe(v);
        }),
        _ => {}
    }
}

#[cfg(test)]
mod tests;
