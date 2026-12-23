//! Changes to the group and the tag keys that sessions bring, and what follows from them.

use std::collections::BTreeSet;

use zeroize::Zeroizing;

use super::{Control, SessionEntry, Shared};
use crate::group::Group;
use crate::identity::DeviceId;
use crate::membership::{MemberEvent, MemberKind};
use crate::session::frame::RecordKind;
use crate::session::host::{Delivery, EndReason};
use crate::session::node::supervisor::Command;
use crate::session::record::{decode_keys, decode_members, encode_keys, encode_members};
use crate::session::rekey::RekeyEnvelope;
use crate::session::tag_keys::TagKeyRing;

impl Shared {
    /// Handles a control record from `peer`.
    pub(crate) async fn on_record(
        &self,
        peer: DeviceId,
        kind: RecordKind,
        body: &[u8],
    ) -> Result<(), EndReason> {
        match kind {
            RecordKind::Members => {
                let events = decode_members(body).ok_or(EndReason::Protocol)?;
                self.merge_members(peer, &events).await
            }
            RecordKind::Keys => {
                let envelopes = decode_keys(body).ok_or(EndReason::Protocol)?;
                self.merge_keys(peer, &envelopes).await;
                Ok(())
            }
            RecordKind::Close => Err(EndReason::ClosedByPeer),
            _ => Err(EndReason::Protocol),
        }
    }

    /// Merges events from `source`. Then fails when this device or `source` is not a current member. Events
    /// that would make the group larger than allowed are refused whole, and end the session as a protocol
    /// error: nothing of them is stored or passed on.
    pub(crate) async fn merge_members(
        &self,
        source: DeviceId,
        events: &[MemberEvent],
    ) -> Result<(), EndReason> {
        let now = self.now();
        let changed = {
            let mut state = self.lock();
            let merged = state.group.merged(events, now).map_err(|error| {
                tracing::warn!(%error, "refused a peer's membership events");
                EndReason::Protocol
            })?;
            if merged.events() == state.group.events() {
                None
            } else {
                state.group.clone_from(&merged);
                Some(merged)
            }
        };
        if let Some(group) = changed {
            self.group_changed(&group, Some(source)).await;
        }
        let members = self.lock().group.members();
        if !members.is_member(self.me) {
            return Err(EndReason::Removed);
        }
        if !members.is_member(source) {
            return Err(EndReason::NotAMember);
        }
        Ok(())
    }

    /// Takes a group from the layer above (for example with a removal it signed), merged with what is known.
    pub(crate) async fn adopt_group(&self, group: &Group) {
        let now = self.now();
        let changed = {
            let mut state = self.lock();
            match group.merged(state.group.events(), now) {
                Ok(merged) if merged.events() != state.group.events() => {
                    state.group.clone_from(&merged);
                    Some(merged)
                }
                Ok(_) => None,
                Err(error) => {
                    tracing::error!(%error, "could not take the changed group");
                    None
                }
            }
        };
        if let Some(group) = changed {
            self.group_changed(&group, None).await;
        }
    }

    /// After the group changed: hand it to the host; stop when this device was removed; otherwise close the
    /// sessions of devices that are no longer members (telling each who removed it), pass the events on to
    /// the other sessions, and rotate the tag key when due.
    async fn group_changed(&self, group: &Group, source: Option<DeviceId>) {
        self.deliver(Delivery::Members(Box::new(group.clone())))
            .await;
        let members = group.members();
        if !members.is_member(self.me) {
            let entries: Vec<SessionEntry> = {
                let mut state = self.lock();
                state.removed = true;
                state.sessions.values().cloned().collect()
            };
            for entry in entries {
                entry.close(EndReason::Removed);
            }
            if members.is_removed(self.me) {
                tracing::warn!("this device was removed from the group");
                self.deliver(Delivery::Removed(members.removed_by(self.me)))
                    .await;
            }
            self.request(Command::Reregister);
            return;
        }
        let sessions: Vec<(DeviceId, SessionEntry)> = {
            let mut state = self.lock();
            let keep: BTreeSet<DeviceId> = members.members.keys().copied().collect();
            state.book.keep_members(&keep);
            state
                .sessions
                .iter()
                .map(|(d, e)| (*d, e.clone()))
                .collect()
        };
        let all = Zeroizing::new(encode_members(group.events()));
        for (peer, entry) in sessions {
            if members.is_member(peer) {
                if Some(peer) != source {
                    entry.post(Control::Send(RecordKind::Members, all.clone()));
                }
                continue;
            }
            let proof = encode_members(&removal_proof(group, peer));
            entry.post(Control::Send(RecordKind::Members, Zeroizing::new(proof)));
            entry.close(EndReason::NotAMember);
        }
        self.rotate_if_due().await;
    }

    /// Makes the next tag key epoch when a removal or the key's age calls for it. A failure is handed to the
    /// host, which tells the person (an exhausted epoch counter means pairing again).
    pub(crate) async fn rotate_if_due(&self) {
        let now = self.now();
        let rotated = {
            let mut state = self.lock();
            let due =
                !state.stopped && !state.removed && state.ring.rotation_due(&state.group, now);
            if !due {
                return;
            }
            let rotated = state.ring.rotated(&self.identity, &state.group, now);
            if let Ok((ring, _)) = &rotated {
                state.ring.clone_from(ring);
            }
            rotated
        };
        match rotated {
            Ok((ring, _)) => {
                tracing::info!("rotated the tag key");
                self.keys_changed(ring, None, true).await;
            }
            Err(error) => {
                tracing::error!(%error, "could not rotate the tag key");
                self.deliver(Delivery::RotationFailed(error)).await;
            }
        }
    }

    /// Merges tag key envelopes from `source`.
    async fn merge_keys(&self, source: DeviceId, envelopes: &[RekeyEnvelope]) {
        let now = self.now();
        let changed = {
            let mut state = self.lock();
            let ring = state.ring.accepting_all(envelopes, &state.group, now);
            if let Some(ring) = &ring {
                state.ring.clone_from(ring);
            }
            ring
        };
        if let Some(ring) = changed {
            // Announced under the new key from the next slot: a new hint within a slot would make the
            // members that follow this address take it for two devices.
            self.keys_changed(ring, Some(source), false).await;
        }
    }

    /// After the tag keys changed: hand them to the host, pass them on to the other members' sessions, and
    /// announce again under the new key at once when `reannounce` (this device rotated it).
    async fn keys_changed(&self, ring: TagKeyRing, source: Option<DeviceId>, reannounce: bool) {
        let now = self.now();
        let body = encode_keys(&ring.envelopes(now));
        self.deliver(Delivery::Keys(Box::new(ring))).await;
        let targets: Vec<SessionEntry> = {
            let state = self.lock();
            let members = state.group.members();
            state
                .sessions
                .iter()
                .filter(|(peer, _)| members.is_member(**peer) && Some(**peer) != source)
                .map(|(_, entry)| entry.clone())
                .collect()
        };
        for entry in targets {
            entry.post(Control::Send(RecordKind::Keys, body.clone()));
        }
        if reannounce {
            self.request(Command::Reregister);
        }
    }
}

/// What a removed `device` needs to see its removal: the removals naming it and the joins that admitted
/// their authors, back to devices it knows. Joins of devices added later are not included.
fn removal_proof(group: &Group, device: DeviceId) -> Vec<MemberEvent> {
    let events = group.events();
    let mut proof: Vec<MemberEvent> = events
        .iter()
        .filter(|e| matches!(&e.kind, MemberKind::Remove { device: d, .. } if *d == device))
        .cloned()
        .collect();
    let mut needed: BTreeSet<DeviceId> = proof.iter().map(|e| e.author).collect();
    let mut pending: Vec<DeviceId> = needed.iter().copied().collect();
    while let Some(author) = pending.pop() {
        let joins = events
            .iter()
            .filter(|e| matches!(&e.kind, MemberKind::Join { device: d, .. } if *d == author));
        for join in joins {
            proof.push(join.clone());
            if needed.insert(join.author) {
                pending.push(join.author);
            }
        }
    }
    proof
}
