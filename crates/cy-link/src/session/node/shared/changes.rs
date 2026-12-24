//! Changes to the group and the tag keys that sessions bring, and what follows from them.

use std::collections::BTreeSet;

use zeroize::Zeroizing;

use super::{Control, SessionEntry, SessionKind, Shared, is_in_group, session_kind, session_peers};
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

    /// Merges events from `source`. Then fails when this device left the group, or there may be no session
    /// with `source` (it is not in the group, or neither of the two is a current member). Events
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
                state.group_version += 1;
                Some((merged, state.group_version))
            }
        };
        if let Some((group, version)) = changed {
            self.group_changed(&group, version, Some(source)).await;
        }
        let members = self.lock().group.members();
        if !is_in_group(&members, self.me) {
            return Err(EndReason::Removed);
        }
        if session_kind(&members, self.me, source).is_none() {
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
                    state.group_version += 1;
                    Some((merged, state.group_version))
                }
                Ok(_) => None,
                Err(error) => {
                    tracing::error!(%error, "could not take the changed group");
                    None
                }
            }
        };
        if let Some((group, version)) = changed {
            self.group_changed(&group, version, None).await;
        }
    }

    /// After the group changed: hand it to the host; stop when this device left the group; otherwise close
    /// the sessions there may no longer be (telling a removed device who removed it), pass the events on to
    /// the other sessions, set up again the ones that now carry something else (a device was quarantined
    /// or confirmed), and rotate the tag key when due. A quarantined device does not stop: it keeps sessions
    /// with the members, for their membership events only. `version` orders the snapshots handed to the
    /// host: two changes handled at once may reach the queue in either order, and the host keeps the latest.
    async fn group_changed(&self, group: &Group, version: u64, source: Option<DeviceId>) {
        self.deliver(Delivery::Members(version, Box::new(group.clone())))
            .await;
        let members = group.members();
        if !is_in_group(&members, self.me) {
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
            let keep: BTreeSet<DeviceId> = session_peers(&members, self.me).into_keys().collect();
            state.book.keep_members(&keep);
            state
                .sessions
                .iter()
                .map(|(d, e)| (*d, e.clone()))
                .collect()
        };
        let all = Zeroizing::new(encode_members(group.events()));
        for (peer, entry) in sessions {
            let Some(kind) = session_kind(&members, self.me, peer) else {
                let proof = encode_members(&removal_proof(group, peer));
                entry.post(Control::Send(RecordKind::Members, Zeroizing::new(proof)));
                entry.close(EndReason::NotAMember);
                continue;
            };
            if Some(peer) != source {
                entry.post(Control::Send(RecordKind::Members, all.clone()));
            }
            if kind != entry.kind {
                // Sent the events first: the session is set up again for what it may carry now.
                entry.close(EndReason::Rehandshake);
            }
        }
        self.rotate_if_due().await;
    }

    /// Makes the next tag key epoch when a removal or the key's age calls for it. A failure is handed to the
    /// host, which tells the person (an exhausted epoch counter means pairing again).
    pub(crate) async fn rotate_if_due(&self) {
        let now = self.now();
        let rotated = {
            let mut state = self.lock();
            // Only a current member makes epochs: the others refuse a notice from a quarantined device.
            // A device other than the founder that holds only the key it received when pairing (or
            // that it had when it was quarantined) waits for the current epoch from a member: one it
            // made from there would be announced under a key no other member knows, and both would
            // stop recognising each other.
            let only_pairing_key =
                state.ring.is_only_unsigned() && state.group.founder() != self.me;
            let due = !state.stopped
                && !state.removed
                && !only_pairing_key
                && state.group.members().is_member(self.me)
                && state.ring.rotation_due(&state.group, now);
            if !due {
                return;
            }
            let rotated = state.ring.rotated(&self.identity, &state.group, now);
            if let Ok((ring, _)) = &rotated {
                state.ring.clone_from(ring);
                state.ring_version += 1;
            }
            rotated.map(|(ring, _)| (ring, state.ring_version))
        };
        match rotated {
            Ok(ring) => {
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
                state.ring_version += 1;
            }
            ring.map(|ring| (ring, state.ring_version))
        };
        if let Some(ring) = changed {
            // Announced under the new key from the next slot: a new hint within a slot would make the
            // members that follow this address take it for two devices.
            self.keys_changed(ring, Some(source), false).await;
        }
    }

    /// After the tag keys changed: hand them to the host, pass them on to the other members' sessions, and
    /// announce again under the new key at once when `reannounce` (this device rotated it). The version
    /// orders the rings handed to the host, as for the group.
    async fn keys_changed(
        &self,
        (ring, version): (TagKeyRing, u64),
        source: Option<DeviceId>,
        reannounce: bool,
    ) {
        let now = self.now();
        let body = encode_keys(&ring.envelopes(now));
        self.deliver(Delivery::Keys(version, Box::new(ring))).await;
        let targets: Vec<SessionEntry> = {
            let state = self.lock();
            let members = state.group.members();
            state
                .sessions
                .iter()
                .filter(|(peer, entry)| {
                    entry.kind == SessionKind::Full
                        && members.is_member(**peer)
                        && Some(**peer) != source
                })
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
