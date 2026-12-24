//! The devices page: the members of the group as the shell shows them, and sync's state.

use cy_engine::Engine;
use cy_link::identity::{full_fingerprint, short_fingerprint};
use cy_link::{DeviceId, Group, Member};

use crate::convert::to_u32;
use crate::runtime::{SyncHub, lock};
use crate::sync_types::device_hex;
use crate::{HiddenItem, SyncDevice, SyncState, SyncStatus};

/// The name of `device` in `group`, or its short fingerprint when it has none.
pub(crate) fn name_of(group: Option<&Group>, device: DeviceId) -> String {
    group
        .and_then(|group| member_name(group, device))
        .unwrap_or_else(|| short_fingerprint(device))
}

fn member_name(group: &Group, device: DeviceId) -> Option<String> {
    let members = group.members();
    members
        .members
        .get(&device)
        .or_else(|| members.quarantined.get(&device))
        .and_then(|member| member.name.clone())
}

/// `device` as the devices page shows it; `None` when it is not in `group` (any more).
pub(crate) fn device_info(
    engine: &Engine,
    group: &Group,
    hub: &SyncHub,
    device: DeviceId,
) -> Option<SyncDevice> {
    let members = group.members();
    if let Some(member) = members.members.get(&device) {
        return Some(describe(engine, group, hub, member, false));
    }
    members
        .quarantined
        .get(&device)
        .map(|member| describe(engine, group, hub, member, true))
}

fn describe(
    engine: &Engine,
    group: &Group,
    hub: &SyncHub,
    member: &Member,
    quarantined: bool,
) -> SyncDevice {
    let device = member.device;
    let online = hub
        .node()
        .is_some_and(|node| node.peers().contains(&device));
    let paused = engine
        .paused_peers()
        .into_iter()
        .find(|(peer, _)| *peer == device)
        .map(|(_, reason)| reason.into());
    SyncDevice {
        device_id: device_hex(device),
        name: member.name.clone(),
        short_fingerprint: short_fingerprint(device),
        fingerprint: full_fingerprint(device),
        platform: member.platform.into(),
        is_this_device: engine.sync_device() == Some(device),
        added_by_id: device_hex(member.added_by),
        added_by_name: member_name(group, member.added_by),
        joined_at_ms: member.joined_at.wall_ms(),
        last_seen_ms: lock(&hub.last_seen).get(&device).copied(),
        online,
        quarantined,
        paused,
    }
}

/// Every device of the group: members first (this device first among them), then quarantined.
pub(crate) fn all_devices(engine: &Engine, hub: &SyncHub) -> Vec<SyncDevice> {
    let Some(group) = engine.sync_group() else {
        return Vec::new();
    };
    let members = group.members();
    let mut devices: Vec<SyncDevice> = members
        .members
        .values()
        .map(|member| describe(engine, group, hub, member, false))
        .chain(
            members
                .quarantined
                .values()
                .map(|member| describe(engine, group, hub, member, true)),
        )
        .collect();
    devices.sort_by_key(|device| (device.quarantined, !device.is_this_device));
    devices
}

/// Whether this device was removed from its group. A quarantined device is not: sync keeps
/// running for it, carrying membership events only, so that it learns when a member confirms it.
pub(crate) fn is_removed(engine: &Engine) -> bool {
    match (engine.sync_group(), engine.sync_device()) {
        (Some(group), Some(me)) => {
            let members = group.members();
            !members.is_member(me) && !members.is_quarantined(me)
        }
        _ => false,
    }
}

/// Whether sync should run: set up, in the group (a member or quarantined), switched on and not
/// paused.
pub(crate) fn wants_node(engine: &Engine) -> bool {
    let settings = engine.settings();
    engine.is_sync_set_up() && settings.sync_enabled && !settings.sync_paused && !is_removed(engine)
}

impl SyncHub {
    /// Sync's state now.
    pub(crate) fn status(&self, engine: &Engine) -> SyncStatus {
        let node = self.node();
        let connected = node.as_ref().map_or(0, |node| to_u32(node.peers().len()));
        let settings = engine.settings();
        let state = if !engine.is_sync_set_up() {
            SyncState::NotSetUp
        } else if is_removed(engine) {
            SyncState::Removed
        } else if !settings.sync_enabled {
            SyncState::Off
        } else if settings.sync_paused {
            SyncState::Paused
        } else if node.is_some_and(|node| node.is_listening()) {
            SyncState::Running
        } else {
            SyncState::NoApprovedNetwork
        };
        SyncStatus { state, connected }
    }
}

/// The soft-deleted items, with the names of the devices that hid them.
pub(crate) fn hidden_items(engine: &mut Engine) -> Result<Vec<HiddenItem>, crate::SupercyError> {
    let hidden = engine.recently_hidden()?;
    let group = engine.sync_group();
    Ok(hidden
        .into_iter()
        .map(|hidden| HiddenItem {
            item: hidden.summary.into(),
            restorable_until_ms: hidden.restorable_until_ms,
            deleted_by_id: hidden.deleted_by.map(device_hex),
            deleted_by_name: hidden
                .deleted_by
                .and_then(|device| group.and_then(|group| member_name(group, device))),
        })
        .collect())
}
