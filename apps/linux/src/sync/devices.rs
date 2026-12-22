//! The devices window's content: one line per device of the group, what can be done with each,
//! the items other devices deleted here, and this computer's name.

use cy_ffi::{DevicePlatform, HiddenItem, PeerPauseReason, SyncDevice};

use super::fill;
use super::when::{ago, span};
use crate::history::row_title;
use crate::strings::SyncStrings;

/// Longest device name, in characters (as the core checks it).
pub const NAME_MAX_CHARS: usize = 32;
/// Characters of a deleted item's preview in its row.
const HIDDEN_PREVIEW_CHARS: usize = 60;
/// Separates the parts of a row.
const SEPARATOR: &str = " · ";

/// The platform's name.
#[must_use]
pub fn platform_name(platform: DevicePlatform, strings: &SyncStrings) -> &'static str {
    match platform {
        DevicePlatform::MacOs => "macOS",
        DevicePlatform::Windows => "Windows",
        DevicePlatform::Linux => "Linux",
        DevicePlatform::Ios => "iOS",
        DevicePlatform::Android => "Android",
        DevicePlatform::Other => strings.other_platform,
    }
}

/// Why sync with a device paused, in words.
#[must_use]
pub fn pause_reason(reason: PeerPauseReason, strings: &SyncStrings) -> &'static str {
    match reason {
        PeerPauseReason::ManyDeletes => strings.many_deletes,
        PeerPauseReason::EvictsLocalHistory => strings.evicts_history,
    }
}

/// A device's name with its short fingerprint, which tells same-named devices apart (T9).
#[must_use]
pub fn label(device: &SyncDevice, strings: &SyncStrings) -> String {
    let name = device.name.as_deref().unwrap_or(strings.unnamed);
    format!("{name}{SEPARATOR}{}", device.short_fingerprint)
}

/// A device's line in the list: name and fingerprint, platform, this computer, who added it, when it
/// joined, whether it is online or when it was last seen, and whether it waits for confirmation
/// or is paused (and why).
#[must_use]
pub fn row(device: &SyncDevice, now_ms: u64, strings: &SyncStrings) -> String {
    let mut parts = vec![
        label(device, strings),
        platform_name(device.platform, strings).to_owned(),
    ];
    if device.is_this_device {
        parts.push(strings.this_device.to_owned());
    } else {
        let adder = device
            .added_by_name
            .as_deref()
            .unwrap_or(strings.another_device);
        if device.added_by_id != device.device_id {
            parts.push(fill(strings.added_by, &[adder]));
        }
    }
    parts.push(fill(
        strings.joined,
        &[&ago(now_ms, device.joined_at_ms, strings)],
    ));
    if !device.is_this_device {
        parts.push(match (device.online, device.last_seen_ms) {
            (true, _) => strings.online.to_owned(),
            (false, Some(seen)) => fill(strings.last_seen, &[&ago(now_ms, seen, strings)]),
            (false, None) => strings.not_seen.to_owned(),
        });
    }
    if device.quarantined {
        parts.push(strings.quarantined.to_owned());
    }
    if let Some(reason) = device.paused {
        parts.push(fill(strings.paused_row, &[pause_reason(reason, strings)]));
    }
    parts.join(SEPARATOR)
}

/// What can be done with a device in the list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Actions {
    /// It waits for a member to vouch for it.
    pub confirm: bool,
    /// Sync with it is paused here.
    pub resume: bool,
    /// It can be removed (any device but this one).
    pub remove: bool,
}

/// What can be done with `device`; nothing when no device is selected.
#[must_use]
pub fn actions(device: Option<&SyncDevice>) -> Actions {
    let Some(device) = device else {
        return Actions::default();
    };
    Actions {
        confirm: device.quarantined,
        resume: device.paused.is_some(),
        remove: !device.is_this_device,
    }
}

/// This computer's name in the group, when it is in one and has a name.
#[must_use]
pub fn this_name(devices: &[SyncDevice]) -> Option<String> {
    devices
        .iter()
        .find(|device| device.is_this_device)
        .and_then(|device| device.name.clone())
}

/// A deleted item's line: what it shows, who deleted it, and how long it can be restored.
#[must_use]
pub fn hidden_row(
    hidden: &HiddenItem,
    now_ms: u64,
    strings: &SyncStrings,
    image_word: &str,
) -> String {
    let title = row_title(&hidden.item, HIDDEN_PREVIEW_CHARS, image_word);
    let by = match (&hidden.deleted_by_id, &hidden.deleted_by_name) {
        (None, _) => strings.deleted_here.to_owned(),
        (Some(_), Some(name)) => fill(strings.deleted_by, &[name]),
        (Some(_), None) => fill(strings.deleted_by, &[strings.another_device]),
    };
    let left = span(hidden.restorable_until_ms.saturating_sub(now_ms), strings);
    [title, by, fill(strings.restorable, &[&left])].join(SEPARATOR)
}

/// Whether `name` can name a device: 1 to 32 characters, no spaces at either end, no control
/// characters (the core's own rule, checked first so the person hears why).
#[must_use]
pub fn is_valid_name(name: &str) -> bool {
    let count = name.chars().count();
    (1..=NAME_MAX_CHARS).contains(&count)
        && name.trim() == name
        && !name.chars().any(char::is_control)
}

/// The name offered for this computer: the computer's name made valid (control characters dropped,
/// trimmed, cut to 32 characters), or `fallback` when nothing is left. Only a suggestion: the
/// person can change it before pairing.
#[must_use]
pub fn suggested_name(computer: &str, fallback: &str) -> String {
    let cleaned: String = computer.chars().filter(|c| !c.is_control()).collect();
    let cut: String = cleaned.trim().chars().take(NAME_MAX_CHARS).collect();
    let name = cut.trim_end().to_owned();
    if name.is_empty() {
        fallback.to_owned()
    } else {
        name
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::strings::Strings;
    use cy_ffi::{ItemKind, ItemSummary, Language};

    const MINUTE: u64 = 60_000;
    const DAY: u64 = 24 * 60 * MINUTE;
    const NOW: u64 = 1_900_000_000_000;

    fn english() -> &'static SyncStrings {
        &Strings::for_language(Language::English, false).sync
    }

    /// A demo device of the group.
    pub(crate) fn device(name: Option<&str>, fingerprint: &str) -> SyncDevice {
        SyncDevice {
            device_id: "b".repeat(64),
            name: name.map(str::to_owned),
            short_fingerprint: fingerprint.to_owned(),
            fingerprint: format!("{fingerprint}-0000-0000"),
            platform: DevicePlatform::MacOs,
            is_this_device: false,
            added_by_id: "a".repeat(64),
            added_by_name: Some("Office PC".into()),
            joined_at_ms: NOW - 3 * DAY,
            last_seen_ms: Some(NOW - 5 * MINUTE),
            online: false,
            quarantined: false,
            paused: None,
        }
    }

    fn summary(preview: &str) -> ItemSummary {
        ItemSummary {
            id: "0".repeat(32),
            kind: ItemKind::Text,
            preview: preview.into(),
            pinned: false,
            last_used_ms: NOW,
            first_copied_ms: NOW,
            source_bundle_id: None,
            source_name: None,
            image_width: None,
            image_height: None,
            size_bytes: 12,
            sensitive_until_ms: None,
            truncated: false,
            copy_count: 1,
            pin_key: None,
            matches: Vec::new(),
        }
    }

    #[test]
    fn a_row_tells_who_where_and_when() {
        let strings = english();
        let laptop = device(Some("Demo Laptop"), "1A2B");
        assert_eq!(
            row(&laptop, NOW, strings),
            "Demo Laptop · 1A2B · macOS · added by Office computer · joined 3 days ago · last seen 5 min ago"
        );
        let online = SyncDevice {
            online: true,
            name: None,
            platform: DevicePlatform::Other,
            added_by_name: None,
            ..laptop.clone()
        };
        assert_eq!(
            row(&online, NOW, strings),
            "Unnamed device · 1A2B · Other · added by another device · joined 3 days ago · online"
        );
        let me = SyncDevice {
            is_this_device: true,
            platform: DevicePlatform::Windows,
            added_by_id: "b".repeat(64),
            ..laptop.clone()
        };
        assert_eq!(
            row(&me, NOW, strings),
            "Demo Laptop · 1A2B · Windows · this computer · joined 3 days ago"
        );
        let founder = SyncDevice {
            added_by_id: "b".repeat(64),
            last_seen_ms: None,
            platform: DevicePlatform::Linux,
            ..laptop
        };
        assert_eq!(
            row(&founder, NOW, strings),
            "Demo Laptop · 1A2B · Linux · joined 3 days ago · not seen yet"
        );
    }

    #[test]
    fn quarantined_and_paused_devices_say_so_and_offer_their_action() {
        let strings = english();
        let waiting = SyncDevice {
            quarantined: true,
            platform: DevicePlatform::Ios,
            ..device(Some("Demo Phone"), "C3D4")
        };
        assert!(row(&waiting, NOW, strings).ends_with("waiting for confirmation"));
        assert_eq!(
            actions(Some(&waiting)),
            Actions {
                confirm: true,
                resume: false,
                remove: true
            }
        );
        let paused = SyncDevice {
            paused: Some(PeerPauseReason::ManyDeletes),
            platform: DevicePlatform::Android,
            ..device(Some("Demo Tablet"), "E5F6")
        };
        assert!(row(&paused, NOW, strings).ends_with("paused: it deleted many items at once"));
        assert!(actions(Some(&paused)).resume);
        let me = SyncDevice {
            is_this_device: true,
            ..device(Some("Demo PC"), "0001")
        };
        assert_eq!(actions(Some(&me)), Actions::default());
        assert_eq!(actions(None), Actions::default());
        assert_eq!(
            pause_reason(PeerPauseReason::EvictsLocalHistory, strings),
            strings.evicts_history
        );
    }

    #[test]
    fn this_name_is_the_name_of_this_pc() {
        let me = SyncDevice {
            is_this_device: true,
            ..device(Some("Demo PC"), "0001")
        };
        let other = device(Some("Demo Laptop"), "1A2B");
        assert_eq!(this_name(&[other.clone(), me]), Some("Demo PC".into()));
        assert_eq!(this_name(&[other]), None);
    }

    #[test]
    fn hidden_rows_say_who_deleted_and_how_long_is_left() {
        let strings = english();
        let mut hidden = HiddenItem {
            item: summary("demo\ntext"),
            restorable_until_ms: NOW + 6 * DAY + MINUTE,
            deleted_by_id: Some("b".repeat(64)),
            deleted_by_name: Some("Demo Laptop".into()),
        };
        assert_eq!(
            hidden_row(&hidden, NOW, strings, "Image"),
            "demo text · deleted by Demo Laptop · 6 days left"
        );
        hidden.deleted_by_name = None;
        assert!(hidden_row(&hidden, NOW, strings, "Image").contains("deleted by another device"));
        hidden.deleted_by_id = None;
        hidden.restorable_until_ms = NOW;
        assert_eq!(
            hidden_row(&hidden, NOW, strings, "Image"),
            "demo text · deleted on this computer · 1 min left"
        );
    }

    #[test]
    fn names_follow_the_core_rule_and_suggestions_are_valid() {
        assert!(is_valid_name("Demo PC"));
        assert!(!is_valid_name(""));
        assert!(!is_valid_name(" Demo"));
        assert!(!is_valid_name("Demo\tPC"));
        assert!(!is_valid_name(&"x".repeat(33)));
        assert!(is_valid_name(&"界".repeat(32)));
        assert_eq!(suggested_name("DEMO-PC", "Windows PC"), "DEMO-PC");
        assert_eq!(suggested_name("  \u{7}  ", "Windows PC"), "Windows PC");
        let long = format!("{} tail", "x".repeat(31));
        let suggested = suggested_name(&long, "Windows PC");
        assert_eq!(suggested, "x".repeat(31));
        assert!(is_valid_name(&suggested));
    }

    #[test]
    fn platforms_have_names() {
        let strings = english();
        assert_eq!(platform_name(DevicePlatform::Ios, strings), "iOS");
        assert_eq!(platform_name(DevicePlatform::Android, strings), "Android");
        assert_eq!(platform_name(DevicePlatform::Linux, strings), "Linux");
        assert_eq!(label(&device(Some("Demo"), "ABCD"), strings), "Demo · ABCD");
    }
}
