//! The tray's Sync submenu: a status line, switching sync on or off, pausing it, the network
//! choice (H7), pairing and the devices window, each offered only when it can be done.

use cy_ffi::{NetworkStatus, SyncKeyProblem, SyncState, SyncStatus};

use super::fill;
use crate::strings::SyncStrings;

/// An entry of the Sync submenu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncItem {
    /// Switch sync on or off.
    Enabled,
    /// Pause or resume sync.
    Paused,
    /// Let sync use the networks this PC is on now, or stop it from using them.
    ThisNetwork,
    /// Forget every approved network (asks first).
    ForgetNetworks,
    /// Open a pairing window to add a device.
    Add,
    /// Join another device's pairing window.
    Join,
    /// The devices window.
    Devices,
}

/// Every entry, in menu order.
pub const SYNC_ITEMS: [SyncItem; 7] = [
    SyncItem::Enabled,
    SyncItem::Paused,
    SyncItem::ThisNetwork,
    SyncItem::ForgetNetworks,
    SyncItem::Add,
    SyncItem::Join,
    SyncItem::Devices,
];

/// What the menu needs to know about sync.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncMenuState {
    /// Sync's state.
    pub status: SyncStatus,
    /// The setting: sync is switched on.
    pub enabled: bool,
    /// The setting: sync is paused.
    pub paused: bool,
    /// The networks of this PC's cards, as the core sees them.
    pub networks: Vec<NetworkStatus>,
    /// Why the group's key could not be renewed, while that lasts.
    pub key_problem: Option<SyncKeyProblem>,
}

/// One entry as shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Which entry.
    pub item: SyncItem,
    /// Shown ticked.
    pub checked: bool,
    /// Can be chosen (shown grey otherwise).
    pub enabled: bool,
    /// A separator goes before it.
    pub separated: bool,
}

/// Whether sync uses the networks this PC is on now: at least one can be approved and every
/// one that can is.
#[must_use]
pub fn on_this_network(networks: &[NetworkStatus]) -> bool {
    let approvable: Vec<&NetworkStatus> = networks
        .iter()
        .filter(|network| network.can_approve)
        .collect();
    !approvable.is_empty() && approvable.iter().all(|network| network.approved)
}

/// The entries for `state`.
#[must_use]
pub fn entries(state: &SyncMenuState) -> Vec<Entry> {
    let set_up = !matches!(state.status.state, SyncState::NotSetUp | SyncState::Removed);
    let approvable = state.networks.iter().any(|network| network.can_approve);
    SYNC_ITEMS
        .into_iter()
        .map(|item| {
            let (checked, enabled) = match item {
                SyncItem::Enabled => (state.enabled && set_up, set_up),
                SyncItem::Paused => (state.paused && set_up, set_up && state.enabled),
                SyncItem::ThisNetwork => (on_this_network(&state.networks), set_up && approvable),
                SyncItem::ForgetNetworks => (false, set_up),
                SyncItem::Add => (false, state.status.state != SyncState::Removed),
                SyncItem::Join => (false, state.status.state == SyncState::NotSetUp),
                SyncItem::Devices => (false, state.status.state != SyncState::NotSetUp),
            };
            Entry {
                item,
                checked,
                enabled,
                separated: matches!(item, SyncItem::ThisNetwork | SyncItem::Add),
            }
        })
        .collect()
}

/// An entry's label.
#[must_use]
pub fn label(item: SyncItem, strings: &SyncStrings) -> &'static str {
    match item {
        SyncItem::Enabled => strings.sync_on,
        SyncItem::Paused => strings.pause,
        SyncItem::ThisNetwork => strings.this_network,
        SyncItem::ForgetNetworks => strings.forget_networks,
        SyncItem::Add => strings.add_device,
        SyncItem::Join => strings.join_device,
        SyncItem::Devices => strings.devices,
    }
}

/// Sync's state in a line, for the top of the menu and the tray tooltip.
#[must_use]
pub fn status_line(status: SyncStatus, strings: &SyncStrings) -> String {
    match status.state {
        SyncState::NotSetUp => strings.state_not_set_up.to_owned(),
        SyncState::Off => strings.state_off.to_owned(),
        SyncState::Paused => strings.state_paused.to_owned(),
        SyncState::Removed => strings.state_removed.to_owned(),
        SyncState::NoApprovedNetwork => strings.state_no_network.to_owned(),
        SyncState::Running => fill(strings.state_running, &[&status.connected.to_string()]),
    }
}

/// What a key problem asks of the person, in a line beside sync's state.
#[must_use]
pub fn key_problem_line(problem: SyncKeyProblem, strings: &SyncStrings) -> &'static str {
    match problem {
        SyncKeyProblem::Exhausted => strings.key_exhausted,
        SyncKeyProblem::Failed => strings.key_failed,
    }
}

/// Sync's state, followed by the key problem (after `separator`) while there is one.
#[must_use]
pub fn status_with_key(
    status: SyncStatus,
    problem: Option<SyncKeyProblem>,
    separator: &str,
    strings: &SyncStrings,
) -> String {
    let line = status_line(status, strings);
    match problem {
        Some(problem) => format!("{line}{separator}{}", key_problem_line(problem, strings)),
        None => line,
    }
}

/// The tray tooltip: the app's name, and sync's state once it is set up, with a key problem on
/// a line of its own.
#[must_use]
pub fn tooltip(
    app_name: &str,
    status: SyncStatus,
    problem: Option<SyncKeyProblem>,
    strings: &SyncStrings,
) -> String {
    if status.state == SyncState::NotSetUp {
        return app_name.to_owned();
    }
    format!(
        "{app_name}\n{}",
        status_with_key(status, problem, "\n", strings)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::Strings;
    use cy_ffi::Language;

    fn english() -> &'static SyncStrings {
        &Strings::for_language(Language::English, false).sync
    }

    fn network(can_approve: bool, approved: bool) -> NetworkStatus {
        NetworkStatus {
            interface: "{00000000-0000-0000-0000-000000000001}".into(),
            ssid: None,
            can_approve,
            approved,
        }
    }

    fn state(state: SyncState, enabled: bool, networks: Vec<NetworkStatus>) -> SyncMenuState {
        SyncMenuState {
            status: SyncStatus {
                state,
                connected: 0,
            },
            enabled,
            paused: false,
            networks,
            key_problem: None,
        }
    }

    fn find(entries: &[Entry], item: SyncItem) -> Entry {
        entries
            .iter()
            .copied()
            .find(|entry| entry.item == item)
            .unwrap_or(Entry {
                item,
                checked: false,
                enabled: false,
                separated: false,
            })
    }

    #[test]
    fn before_pairing_only_adding_and_joining_are_offered() {
        let entries = entries(&state(SyncState::NotSetUp, false, vec![]));
        assert_eq!(entries.len(), SYNC_ITEMS.len());
        let offered: Vec<SyncItem> = entries
            .iter()
            .filter(|entry| entry.enabled)
            .map(|entry| entry.item)
            .collect();
        assert_eq!(offered, [SyncItem::Add, SyncItem::Join]);
    }

    #[test]
    fn a_paired_pc_offers_switching_pausing_networks_and_devices() {
        let running = state(SyncState::Running, true, vec![network(true, true)]);
        let entries = entries(&running);
        let enabled = find(&entries, SyncItem::Enabled);
        assert!(enabled.enabled && enabled.checked);
        assert!(find(&entries, SyncItem::Paused).enabled);
        let this_network = find(&entries, SyncItem::ThisNetwork);
        assert!(this_network.enabled && this_network.checked && this_network.separated);
        assert!(!find(&entries, SyncItem::Join).enabled);
        assert!(find(&entries, SyncItem::Devices).enabled);
        let off = super::entries(&state(SyncState::Off, false, vec![network(false, false)]));
        assert!(!find(&off, SyncItem::Paused).enabled);
        assert!(!find(&off, SyncItem::ThisNetwork).enabled);
        let removed = super::entries(&state(SyncState::Removed, true, vec![]));
        assert!(!find(&removed, SyncItem::Add).enabled);
        assert!(!find(&removed, SyncItem::Enabled).enabled);
        assert!(find(&removed, SyncItem::Devices).enabled);
    }

    #[test]
    fn this_network_is_ticked_when_every_approvable_network_is_approved() {
        assert!(!on_this_network(&[]));
        assert!(!on_this_network(&[network(false, false)]));
        assert!(on_this_network(&[
            network(true, true),
            network(false, false)
        ]));
        assert!(!on_this_network(&[
            network(true, true),
            network(true, false)
        ]));
    }

    #[test]
    fn labels_and_status_lines() {
        let strings = english();
        let labels: std::collections::HashSet<_> = SYNC_ITEMS
            .iter()
            .map(|item| label(*item, strings))
            .collect();
        assert_eq!(labels.len(), SYNC_ITEMS.len());
        let status = |state, connected| SyncStatus { state, connected };
        assert_eq!(
            status_line(status(SyncState::Running, 2), strings),
            "Sync: on · 2 connected"
        );
        for state in [
            SyncState::Off,
            SyncState::Paused,
            SyncState::Removed,
            SyncState::NoApprovedNetwork,
        ] {
            assert!(status_line(status(state, 0), strings).starts_with("Sync: "));
        }
        assert_eq!(
            tooltip("Supercy", status(SyncState::NotSetUp, 0), None, strings),
            "Supercy"
        );
        assert_eq!(
            tooltip("Supercy", status(SyncState::Off, 0), None, strings),
            "Supercy\nSync: off"
        );
    }

    #[test]
    fn a_key_problem_is_shown_beside_the_state() {
        let strings = english();
        let running = SyncStatus {
            state: SyncState::Running,
            connected: 1,
        };
        let exhausted = Some(SyncKeyProblem::Exhausted);
        assert_eq!(
            tooltip("Supercy", running, exhausted, strings),
            format!("Supercy\nSync: on · 1 connected\n{}", strings.key_exhausted)
        );
        assert_eq!(
            status_with_key(running, Some(SyncKeyProblem::Failed), " · ", strings),
            format!("Sync: on · 1 connected · {}", strings.key_failed)
        );
        assert_eq!(
            status_with_key(running, None, " · ", strings),
            "Sync: on · 1 connected"
        );
        assert!(
            tooltip("Supercy", running, exhausted, strings)
                .encode_utf16()
                .count()
                < 128,
            "fits the tray tooltip"
        );
        let chinese = &Strings::for_language(Language::SimplifiedChinese, false).sync;
        assert_ne!(
            key_problem_line(SyncKeyProblem::Exhausted, chinese),
            key_problem_line(SyncKeyProblem::Exhausted, strings)
        );
    }
}
