//! Membership events and the member table.
//!
//! Events merge as a set, and every device computes the member table from the set with the same rules. The
//! rules are fixed points over the set, not a replay in stamp order, because stamps are chosen by each
//! event's author and a stolen device could backdate them. Given the group's pinned founder:
//!
//! 1. **Joined.** The founder's self-join admits it. A `Join` admits a device when its author was admitted
//!    and the join is not stamped before the author's own admission. Any event stamped before its author's
//!    admission counts for nothing. A join carries the new device's **consent**: its signature, made inside
//!    the pairing channel, over the group, its keys, the device that admits it (the join's author) and the
//!    pairing's handshake hash. A join whose consent does not name its author is refused, so no device can
//!    sign another device's join again and pass for the one that added it.
//! 2. **Removed (remove-wins).** A `Remove` names its target and the hash of a join of the target that
//!    counts. Signed by any device that was ever admitted, it removes its target for good, whatever the stamps
//!    say; two devices that remove each other are both removed; a removed device never becomes a member
//!    again. A device that was removed is cut off from sessions, so it never learns the joins of devices added
//!    after that and cannot remove them: a removal naming no join that counts counts for nothing.
//! 3. **Live, at most [`MAX_GROUP_MEMBERS`].** The devices that are neither removed nor over the cap: from the
//!    founder, joins whose authors are live or removed let their devices in, in rounds and in canonical order
//!    within a round, until the group holds [`MAX_GROUP_MEMBERS`]. A device over the cap is not in the group;
//!    its join and its events are dropped.
//! 4. **Trusted.** Current members are reached from the founder through joins and confirmations whose
//!    authors are current members themselves. A live device admitted only by a device that was later removed
//!    is **quarantined**: it is listed, with who added it, but is not a member until a current member signs a
//!    `Confirm` for it.
//! 5. **Names.** A device may only rename itself; its latest rename wins. Names are not security relevant, so
//!    the stamp order decides.
//!
//! The set cleans itself (see [`merge_events`] and `table`): it keeps only what the table above needs. Live
//! devices keep their events; a removed device keeps its join and the removals that remove it (a tombstone),
//! and only while a live device admitted or removed it, or another kept removal needs it; every other event of
//! a removed or over-the-cap device is dropped. So once a device that filled the group with devices of its own
//! is removed, and those devices are removed, nothing of them is left but their tombstones, and nothing at all
//! of the devices it made and removed again itself.
//!
//! Received events stamped more than [`MAX_CLOCK_AHEAD_MS`] ahead of the receiver's clock are refused when
//! they are merged, and the merged set is bounded so that it can always be stored, sent and still take a
//! removal (see [`merge_events`]).
//!
//! Known limits: a removed device can still remove the devices whose joins it saw before it was removed
//! (indistinguishable from a removal it signed in time). Removal of every device that could vouch for the
//! others — for example the founder, when it added everyone — leaves the rest quarantined. A member that is
//! admitted before another can, by stamping its own joins early, take the last places of a full group from
//! devices admitted later; removing it and its devices gives them back (they pair again). A device that a
//! member made and removed again itself loses its tombstone once that member is removed; a device that was
//! away since before that removal can bring it back, quarantined, until it is removed again.

use std::collections::{BTreeMap, BTreeSet};

use cy_model::Hlc;

use crate::group::GroupId;
use crate::identity::{DeviceId, Identity, verify, verify_dx_cert};

pub(crate) mod codec;
mod merge;
mod table;

pub use codec::DecodeError;
pub(crate) use merge::appended;
pub use merge::{
    MAX_EVENT_BYTES, MAX_EVENTS, MAX_EVENTS_PER_AUTHOR, MAX_OTHER_BYTES, MAX_OTHER_PER_AUTHOR,
    REMOVE_RESERVE_BYTES, REMOVE_RESERVE_EVENTS, TooManyEvents, merge_events,
};
pub use table::membership;

/// The most devices a group may have, quarantined ones included.
pub const MAX_GROUP_MEMBERS: usize = 16;
/// Received events stamped further ahead of this device's clock are refused.
pub const MAX_CLOCK_AHEAD_MS: u64 = 10 * 60 * 1000;

/// Domain separation for event signatures.
const EVENT_CONTEXT: &[u8] = b"supercy member v1";
/// Domain separation for event hashes.
const EVENT_HASH_CONTEXT: &[u8] = b"supercy member event v1";
/// Domain separation for a new device's consent to be admitted.
const CONSENT_CONTEXT: &[u8] = b"supercy member consent v1";

/// The platform a device said it runs on when it joined; shown on the devices page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Platform {
    /// macOS.
    MacOs,
    /// Windows.
    Windows,
    /// Linux.
    Linux,
    /// iOS or iPadOS.
    Ios,
    /// Android.
    Android,
    /// A platform a newer version knows.
    Other(u64),
}

impl Platform {
    /// The platform this build runs on.
    #[must_use]
    pub const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else if cfg!(target_os = "ios") {
            Self::Ios
        } else if cfg!(target_os = "android") {
            Self::Android
        } else {
            Self::Linux
        }
    }
}

/// What a membership event says.
#[derive(Debug, Clone, PartialEq)]
pub enum MemberKind {
    /// `device` joins, with the X25519 key it uses in handshakes and the certificate binding that key to it.
    Join {
        /// The new member.
        device: DeviceId,
        /// Its X25519 static public key.
        dx_public: [u8; 32],
        /// Its signature over the group id and `dx_public`.
        dx_cert: [u8; 64],
        /// Its platform.
        platform: Platform,
        /// What its consent is bound to: the pairing channel's handshake hash (random for the founder).
        nonce: [u8; 32],
        /// Its signature over the group, itself, `dx_public`, the admitting device (the join's author) and
        /// `nonce` ([`consent_message`]).
        consent: [u8; 64],
    },
    /// `device` is removed for good.
    Remove {
        /// The removed member.
        device: DeviceId,
        /// The [`event_hash`] of a join of `device` that counts; a removal that names no such join counts for
        /// nothing.
        join: [u8; 32],
    },
    /// `device` takes a new name.
    Rename {
        /// The renamed member, which must be the author.
        device: DeviceId,
        /// The new name.
        name: String,
    },
    /// A current member vouches for a quarantined `device`.
    Confirm {
        /// The confirmed device.
        device: DeviceId,
    },
    /// A kind from a newer version: kept, passed on, and ignored when computing members.
    Other {
        /// Its kind number.
        kind: u64,
        /// Its contents, exactly as received.
        body: ciborium::Value,
    },
}

/// A signed change to the group's membership.
#[derive(Debug, Clone, PartialEq)]
pub struct MemberEvent {
    /// What changes.
    pub kind: MemberKind,
    /// Who signed it.
    pub author: DeviceId,
    /// When, by the author's clock.
    pub stamp: Hlc,
    /// The author's Ed25519 signature over the group, the author, the stamp and the kind.
    pub signature: [u8; 64],
}

/// A device in the group, current or quarantined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// Its identity.
    pub device: DeviceId,
    /// Its X25519 key for handshakes.
    pub dx_public: [u8; 32],
    /// Its platform.
    pub platform: Platform,
    /// Its latest name, if it has set one.
    pub name: Option<String>,
    /// The device that signed its join; the founder added itself.
    pub added_by: DeviceId,
    /// The [`event_hash`] of that join, which a removal of this device names.
    pub join: [u8; 32],
    /// The current member whose join or confirmation makes it a member; `None` for the founder and for
    /// quarantined devices.
    pub vouched_by: Option<DeviceId>,
    /// The stamp of its join.
    pub joined_at: Hlc,
}

/// Who is in the group, as computed from its events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Membership {
    /// The device that created the group.
    pub founder: DeviceId,
    /// Current members.
    pub members: BTreeMap<DeviceId, Member>,
    /// Devices added only by devices that were later removed, waiting for a member's confirmation.
    pub quarantined: BTreeMap<DeviceId, Member>,
    /// Devices removed for good whose tombstone the set keeps, each with the devices whose removals of it are
    /// kept: every live one, and the first of the others in canonical order.
    pub removed: BTreeMap<DeviceId, BTreeSet<DeviceId>>,
}

impl Membership {
    /// Whether `device` is a current member.
    #[must_use]
    pub fn is_member(&self, device: DeviceId) -> bool {
        self.members.contains_key(&device)
    }

    /// Whether `device` waits for a confirmation.
    #[must_use]
    pub fn is_quarantined(&self, device: DeviceId) -> bool {
        self.quarantined.contains_key(&device)
    }

    /// Whether `device` was removed; it is refused forever.
    #[must_use]
    pub fn is_removed(&self, device: DeviceId) -> bool {
        self.removed.contains_key(&device)
    }

    /// The devices that removed `device`; empty when it was not removed.
    #[must_use]
    pub fn removed_by(&self, device: DeviceId) -> BTreeSet<DeviceId> {
        self.removed.get(&device).cloned().unwrap_or_default()
    }

    /// Whether no more devices may be paired: members and quarantined devices together reach
    /// [`MAX_GROUP_MEMBERS`].
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.members.len() + self.quarantined.len() >= MAX_GROUP_MEMBERS
    }
}

/// Signs a new event as `author`.
#[must_use]
pub fn sign_event(
    author: &Identity,
    group_id: &GroupId,
    kind: MemberKind,
    stamp: Hlc,
) -> MemberEvent {
    let signature = author.sign(&event_message(group_id, author.device_id(), &kind, stamp));
    MemberEvent {
        kind,
        author: author.device_id(),
        stamp,
        signature,
    }
}

/// What a new device presents to be admitted: its keys, its certificate for the group, and its consent naming
/// the device that admits it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Newcomer {
    /// The new device.
    pub device: DeviceId,
    /// Its X25519 static public key.
    pub dx_public: [u8; 32],
    /// Its signature over the group id and `dx_public`.
    pub dx_cert: [u8; 64],
    /// Its platform.
    pub platform: Platform,
    /// What the consent is bound to: the pairing channel's handshake hash.
    pub nonce: [u8; 32],
    /// Its signature over [`consent_message`].
    pub consent: [u8; 64],
}

impl Newcomer {
    /// The newcomer `identity` (already certified for `group_id`) consenting to be admitted by `admitter`,
    /// bound to `nonce`.
    #[must_use]
    pub fn consenting(
        identity: &Identity,
        group_id: &GroupId,
        admitter: DeviceId,
        nonce: [u8; 32],
        platform: Platform,
    ) -> Self {
        let dx_public = identity.dx_public();
        Self {
            device: identity.device_id(),
            dx_public,
            dx_cert: identity.dx_cert(),
            platform,
            nonce,
            consent: identity.sign(&consent_message(
                group_id,
                identity.device_id(),
                &dx_public,
                admitter,
                &nonce,
            )),
        }
    }

    /// Whether the certificate binds the key to the device for `group_id`, and the consent names `admitter`.
    #[must_use]
    pub fn is_valid(&self, group_id: &GroupId, admitter: DeviceId) -> bool {
        verify_dx_cert(self.device, group_id, &self.dx_public, &self.dx_cert)
            && verify(
                self.device,
                &consent_message(
                    group_id,
                    self.device,
                    &self.dx_public,
                    admitter,
                    &self.nonce,
                ),
                &self.consent,
            )
    }

    /// The join `admitter` signs for this device.
    #[must_use]
    pub fn join(&self) -> MemberKind {
        MemberKind::Join {
            device: self.device,
            dx_public: self.dx_public,
            dx_cert: self.dx_cert,
            platform: self.platform,
            nonce: self.nonce,
            consent: self.consent,
        }
    }
}

/// What a new device signs to consent to be admitted to `group_id` by `admitter`: its id and key, the
/// admitting device and the nonce (the pairing channel's handshake hash).
#[must_use]
pub fn consent_message(
    group_id: &GroupId,
    device: DeviceId,
    dx_public: &[u8; 32],
    admitter: DeviceId,
    nonce: &[u8; 32],
) -> Vec<u8> {
    [
        CONSENT_CONTEXT,
        group_id,
        &device.0,
        dx_public,
        &admitter.0,
        nonce,
    ]
    .concat()
}

/// Whether the event is signed by its author for this group, and a join's certificate is valid and its
/// consent names its author as the admitting device.
#[must_use]
pub fn verify_event(group_id: &GroupId, event: &MemberEvent) -> bool {
    let message = event_message(group_id, event.author, &event.kind, event.stamp);
    if !verify(event.author, &message, &event.signature) {
        return false;
    }
    match &event.kind {
        MemberKind::Join {
            device,
            dx_public,
            dx_cert,
            platform,
            nonce,
            consent,
        } => Newcomer {
            device: *device,
            dx_public: *dx_public,
            dx_cert: *dx_cert,
            platform: *platform,
            nonce: *nonce,
            consent: *consent,
        }
        .is_valid(group_id, event.author),
        _ => true,
    }
}

/// The hash that names an event: BLAKE3 of the event's canonical CBOR, signature included.
#[must_use]
pub fn event_hash(event: &MemberEvent) -> [u8; 32] {
    let mut bytes = Vec::new();
    // Serializing an in-memory value into a Vec cannot fail.
    let _ = ciborium::ser::into_writer(&codec::event_to_value(event), &mut bytes);
    let mut hasher = blake3::Hasher::new();
    hasher.update(EVENT_HASH_CONTEXT);
    hasher.update(&bytes);
    *hasher.finalize().as_bytes()
}

/// What a signature covers: context, group, author, stamp and the canonical CBOR of the kind.
fn event_message(group_id: &GroupId, author: DeviceId, kind: &MemberKind, stamp: Hlc) -> Vec<u8> {
    [
        EVENT_CONTEXT,
        group_id,
        &author.0,
        &stamp.to_bytes(),
        &codec::encode_kind(kind),
    ]
    .concat()
}

/// Orders events totally: stamp, author, content, signature.
pub(crate) type SortKey = (Hlc, DeviceId, Vec<u8>, [u8; 64]);

pub(crate) fn sort_key(event: &MemberEvent) -> SortKey {
    (
        event.stamp,
        event.author,
        codec::encode_kind(&event.kind),
        event.signature,
    )
}

#[cfg(test)]
mod tests;
