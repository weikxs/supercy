//! User settings: validated, stored sealed in the history database.
//!
//! Settings the shell alone acts on (shortcuts, popup position, appearance) live here too, so
//! there is one validated, encrypted place for everything the user chooses. The choices are in
//! `choices`, the checks in `validate`, and what the engine derives from them in `derive`.

mod choices;
mod derive;
mod validate;

use serde::{Deserialize, Serialize};

pub use choices::{
    CaptureDefault, Language, MenuIcon, PinPositionSetting, PopupPosition, SearchModeSetting,
    SortSetting,
};
pub use validate::{SettingsError, check_pattern};

const KIB: u32 = 1024;
const MIB: u32 = 1024 * KIB;
const MIB_U64: u64 = 1024 * 1024;

/// Default number of unpinned items kept.
pub const DEFAULT_MAX_ITEMS: u32 = 500;
/// Default text limit: 1 MiB.
pub const DEFAULT_MAX_TEXT_BYTES: u32 = MIB;
/// Default limit per image: 5 MiB.
pub const DEFAULT_MAX_IMAGE_BYTES: u32 = 5 * MIB;
/// Default limit for all unpinned images together: 64 MiB.
pub const DEFAULT_MAX_IMAGE_TOTAL_BYTES: u64 = 64 * MIB_U64;
/// Default lifetime of sensitive items: 2 minutes.
pub const DEFAULT_SENSITIVE_TTL_MS: u64 = 2 * 60 * 1000;
/// Default clipboard check interval (decision D-5).
pub const DEFAULT_POLL_INTERVAL_MS: u32 = 500;
/// Default shortcut for the history (decision D-4).
pub const DEFAULT_HISTORY_SHORTCUT: &str = "shift+cmd+v";
/// Default shortcut for a screenshot (decision D-4; used from milestone M4).
pub const DEFAULT_CAPTURE_SHORTCUT: &str = "shift+cmd+2";

/// Password managers ignored out of the box (decision D-3), by bundle identifier. Most of them
/// also mark their copies as concealed; this list covers versions that do not.
pub(crate) const DEFAULT_IGNORED_APPS: &[&str] = &[
    "com.1password.1password",
    "com.agilebits.onepassword7",
    "com.bitwarden.desktop",
    "org.keepassxc.keepassxc",
    "com.apple.keychainaccess",
    "com.apple.Passwords",
    // Windows: the shell reports apps by their executable's name, in lower case.
    "1password.exe",
    "bitwarden.exe",
    "keepassxc.exe",
    "keepass.exe",
];

const TEXT_RANGE: std::ops::RangeInclusive<u32> = KIB..=2 * MIB;
const IMAGE_RANGE: std::ops::RangeInclusive<u32> = 64 * KIB..=8 * MIB;
const IMAGE_TOTAL_RANGE: std::ops::RangeInclusive<u64> = MIB_U64..=1024 * MIB_U64;
const TTL_RANGE: std::ops::RangeInclusive<u64> = 10_000..=24 * 60 * 60 * 1000;
const POLL_RANGE: std::ops::RangeInclusive<u32> = 100..=2_000;
const VISIBLE_ITEMS_RANGE: std::ops::RangeInclusive<u32> = 5..=100;
const IMAGE_PREVIEW_RANGE: std::ops::RangeInclusive<u32> = 16..=400;
const TITLE_LENGTH_RANGE: std::ops::RangeInclusive<u32> = 20..=300;
/// Default longest row title, in characters: the whole preview.
pub(crate) const DEFAULT_TITLE_LENGTH: u32 = 300;
const MAX_LIST_ENTRIES: usize = 256;
const MAX_ENTRY_LEN: usize = 255;
const MAX_SHORTCUT_LEN: usize = 64;

/// What Supercy keeps, for how long, and how it looks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "user switches are naturally on/off values"
)]
pub struct Settings {
    /// Unpinned items kept (50–10 000).
    pub max_items: u32,
    /// Longest text kept, in bytes (1 KiB–2 MiB); longer text is cut.
    pub max_text_bytes: u32,
    /// Largest image kept, in bytes (64 KiB–8 MiB).
    pub max_image_bytes: u32,
    /// All unpinned images together, in bytes (1 MiB–1 GiB).
    pub max_image_total_bytes: u64,
    /// Whether sensitive content is detected and expired.
    pub detect_sensitive: bool,
    /// Lifetime of sensitive items in milliseconds (10 s–24 h).
    pub sensitive_ttl_ms: u64,
    /// Whether content marked auto-generated is kept.
    pub keep_auto_generated: bool,
    /// Apps whose copies are never kept, by bundle identifier.
    pub ignored_apps: Vec<String>,
    /// Allow-list mode: keep only copies from `allowed_apps`.
    pub allow_list_mode: bool,
    /// The allow-list.
    pub allowed_apps: Vec<String>,
    /// Clipboard types that mean "do not keep" (in addition to the built-in markers).
    pub ignored_types: Vec<String>,
    /// Regular expressions: matching text is not kept.
    pub ignore_patterns: Vec<String>,
    /// Keep text, rich text and links.
    pub record_text: bool,
    /// Keep images.
    pub record_images: bool,
    /// Keep copied files (references only).
    pub record_files: bool,
    /// Search mode.
    pub search_mode: SearchModeSetting,
    /// Sort order.
    pub sort: SortSetting,
    /// Where pinned items go.
    pub pin_position: PinPositionSetting,
    /// Paste into the front app after choosing an item (needs Accessibility); else only copy.
    pub paste_automatically: bool,
    /// Paste without formatting by default.
    pub paste_plain_by_default: bool,
    /// Where the history opens.
    pub popup_position: PopupPosition,
    /// Shortcut for the history, such as `shift+cmd+v`.
    pub history_shortcut: String,
    /// Shortcut for a screenshot (milestone M4).
    pub capture_shortcut: String,
    /// Clipboard check interval in milliseconds (100–2000).
    pub poll_interval_ms: u32,
    /// Show spaces, tabs and line breaks in previews.
    pub show_special_chars: bool,
    /// Show the menu bar icon (when hidden, open with the shortcut).
    pub show_menu_icon: bool,
    /// Which menu bar icon.
    pub menu_icon: MenuIcon,
    /// Show the latest copy next to the menu bar icon.
    pub show_recent_in_menu_bar: bool,
    /// Clear the history (except pins) when Supercy quits.
    pub clear_on_quit: bool,
    /// Rows visible in the history before scrolling (5–100).
    pub visible_items: u32,
    /// Height of image previews in the list, in points (16–400).
    pub image_preview_height: u32,
    /// Longest row title in the list, in characters (20–300).
    pub title_length: u32,
    /// What ⏎ does after choosing a screenshot area.
    pub capture_default: CaptureDefault,
    /// Keep pins across restarts (FR-13.10). Off by default: a pin is often temporary and may
    /// show something private, so it is written to disk (encrypted) only when asked for.
    pub restore_pins: bool,
    /// Leave the desktop icons out of screenshots (FR-10.12).
    pub hide_desktop_icons: bool,
    /// Interface language.
    pub language: Language,
    /// Sync the history with paired devices. Off until the user turns it on.
    pub sync_enabled: bool,
    /// Sync is paused: nothing is sent or received, and items copied meanwhile are never synced.
    pub sync_paused: bool,
    /// Write items received from other devices to this device's clipboard (Q7). Off by default:
    /// they are only added to the history.
    pub sync_write_to_clipboard: bool,
    /// Clearing the history clears it on the other devices too (unpinned items only, restorable
    /// for 7 days there), and their clears apply here.
    pub sync_clear: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            max_items: DEFAULT_MAX_ITEMS,
            max_text_bytes: DEFAULT_MAX_TEXT_BYTES,
            max_image_bytes: DEFAULT_MAX_IMAGE_BYTES,
            max_image_total_bytes: DEFAULT_MAX_IMAGE_TOTAL_BYTES,
            detect_sensitive: true,
            sensitive_ttl_ms: DEFAULT_SENSITIVE_TTL_MS,
            keep_auto_generated: false,
            ignored_apps: DEFAULT_IGNORED_APPS
                .iter()
                .map(|app| (*app).to_owned())
                .collect(),
            allow_list_mode: false,
            allowed_apps: Vec::new(),
            ignored_types: Vec::new(),
            ignore_patterns: Vec::new(),
            record_text: true,
            record_images: true,
            record_files: true,
            search_mode: SearchModeSetting::default(),
            sort: SortSetting::default(),
            pin_position: PinPositionSetting::default(),
            paste_automatically: true,
            paste_plain_by_default: false,
            popup_position: PopupPosition::default(),
            history_shortcut: DEFAULT_HISTORY_SHORTCUT.to_owned(),
            capture_shortcut: DEFAULT_CAPTURE_SHORTCUT.to_owned(),
            poll_interval_ms: DEFAULT_POLL_INTERVAL_MS,
            show_special_chars: false,
            show_menu_icon: true,
            menu_icon: MenuIcon::default(),
            show_recent_in_menu_bar: false,
            clear_on_quit: false,
            visible_items: 20,
            image_preview_height: 40,
            title_length: DEFAULT_TITLE_LENGTH,
            capture_default: CaptureDefault::default(),
            restore_pins: false,
            hide_desktop_icons: false,
            language: Language::default(),
            sync_enabled: false,
            sync_paused: false,
            sync_write_to_clipboard: false,
            sync_clear: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use cy_search::{ListOrder, MatchMode, PinPosition, SortOrder};

    use super::*;

    #[test]
    fn defaults_are_valid_and_match_the_agreed_values() {
        let settings = Settings::default();

        assert_eq!(settings.validate(), Ok(()));
        assert_eq!(settings.sensitive_ttl_ms, 120_000);
        assert_eq!(settings.max_image_bytes, 5 * 1024 * 1024);
        assert_eq!(settings.max_image_total_bytes, 64 * 1024 * 1024);
        assert_eq!(settings.poll_interval_ms, 500);
        assert_eq!(settings.history_shortcut, "shift+cmd+v");
        assert_eq!(settings.capture_shortcut, "shift+cmd+2");
        assert!(
            settings
                .filter_policy()
                .ignored_apps
                .contains("org.keepassxc.keepassxc")
        );
        assert!(
            settings
                .filter_policy()
                .ignored_apps
                .contains("keepassxc.exe")
        );
        assert_eq!(settings.filter_policy().allowed_apps, None);
        assert_eq!(settings.limits().max_items, 500);
        assert_eq!(settings.list_order(), ListOrder::default());
        assert_eq!(settings.menu_icon, MenuIcon::Clipboard);
        assert!(!settings.sync_enabled && !settings.sync_paused);
        assert!(!settings.sync_write_to_clipboard && settings.sync_clear);
    }

    #[test]
    fn settings_stored_before_sync_read_with_the_sync_defaults() {
        #[derive(Serialize)]
        struct Older {
            max_items: u32,
            restore_pins: bool,
        }
        let mut stored = Vec::new();
        ciborium::into_writer(
            &Older {
                max_items: 80,
                restore_pins: true,
            },
            &mut stored,
        )
        .unwrap();

        let settings: Settings = ciborium::from_reader(stored.as_slice()).unwrap();

        assert_eq!(settings.max_items, 80);
        assert!(settings.restore_pins);
        assert!(!settings.sync_enabled && !settings.sync_paused);
        assert!(!settings.sync_write_to_clipboard && settings.sync_clear);
        assert_eq!(settings.validate(), Ok(()));
    }

    #[test]
    fn policy_and_order_follow_the_settings() {
        let settings = Settings {
            allow_list_mode: true,
            allowed_apps: vec![" com.example.editor ".into()],
            ignore_patterns: vec!["^otp".into()],
            record_images: false,
            sort: SortSetting::CopyCount,
            pin_position: PinPositionSetting::Bottom,
            ..Settings::default()
        };

        let policy = settings.filter_policy();
        assert_eq!(settings.validated_policy().as_ref(), Ok(&policy));

        assert_eq!(
            policy.allowed_apps,
            Some(["com.example.editor".to_owned()].into())
        );
        assert!(policy.ignore_patterns.is_match("OTP 1"));
        assert!(!policy.record_images);
        assert_eq!(
            settings.list_order(),
            ListOrder {
                sort: SortOrder::CopyCount,
                pins: PinPosition::Bottom
            }
        );
        assert!(check_pattern("(").is_err());
        assert_eq!(MatchMode::from(SearchModeSetting::Mixed), MatchMode::Mixed);
    }
}
