//! The settings the tray's Settings menu changes, and what each choice does to them.

use cy_ffi::{Language, SearchMode, Settings};

use crate::input::HotKey;
use crate::strings::Strings;

/// One entry of the Settings menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preference {
    /// The interface language.
    Language(Language),
    /// Paste into the app in front after choosing (otherwise only copy).
    PasteAutomatically,
    /// Paste without formatting unless Shift says otherwise.
    PastePlainByDefault,
    /// How the search matches.
    Search(SearchMode),
    /// The shortcut that opens the history, as stored (`shift+cmd+v`).
    Shortcut(&'static str),
}

/// Shortcuts offered for the history: Win+Shift+V, Ctrl+Alt+V, Ctrl+Shift+Space, Alt+V.
pub const SHORTCUTS: [&str; 4] = ["shift+cmd+v", "ctrl+opt+v", "ctrl+shift+space", "opt+v"];

/// The menu's entries in order; groups are separated where the kind changes.
pub const ALL: [Preference; 13] = [
    Preference::Language(Language::System),
    Preference::Language(Language::SimplifiedChinese),
    Preference::Language(Language::English),
    Preference::PasteAutomatically,
    Preference::PastePlainByDefault,
    Preference::Search(SearchMode::Fuzzy),
    Preference::Search(SearchMode::Exact),
    Preference::Search(SearchMode::Regex),
    Preference::Search(SearchMode::Mixed),
    Preference::Shortcut(SHORTCUTS[0]),
    Preference::Shortcut(SHORTCUTS[1]),
    Preference::Shortcut(SHORTCUTS[2]),
    Preference::Shortcut(SHORTCUTS[3]),
];

impl Preference {
    /// Whether the entry is ticked for `settings`.
    #[must_use]
    pub fn is_on(self, settings: &Settings) -> bool {
        match self {
            Self::Language(language) => settings.language == language,
            Self::PasteAutomatically => settings.paste_automatically,
            Self::PastePlainByDefault => settings.paste_plain_by_default,
            Self::Search(mode) => settings.search_mode == mode,
            Self::Shortcut(text) => settings.history_shortcut.eq_ignore_ascii_case(text),
        }
    }

    /// Whether the menu ticks the entry: as [`Preference::is_on`], except that a shortcut is
    /// ticked when it is the one registered now (`active`), which differs from the settings
    /// when another app had taken that one and a replacement is used, or none could be.
    #[must_use]
    pub fn is_ticked(self, settings: &Settings, active: Option<HotKey>) -> bool {
        match self {
            Self::Shortcut(text) => active.is_some_and(|key| HotKey::parse(text) == Some(key)),
            other => other.is_on(settings),
        }
    }

    /// `settings` after choosing the entry: a language or search mode is selected, a switch flips.
    #[must_use]
    pub fn applied(self, settings: &Settings) -> Settings {
        let mut changed = settings.clone();
        match self {
            Self::Language(language) => changed.language = language,
            Self::PasteAutomatically => changed.paste_automatically = !settings.paste_automatically,
            Self::PastePlainByDefault => {
                changed.paste_plain_by_default = !settings.paste_plain_by_default;
            }
            Self::Search(mode) => changed.search_mode = mode,
            Self::Shortcut(text) => text.clone_into(&mut changed.history_shortcut),
        }
        changed
    }

    /// The entry's label.
    #[must_use]
    pub fn label(self, strings: &Strings) -> String {
        let fixed = match self {
            Self::Language(Language::System) => strings.language_system,
            Self::Language(Language::SimplifiedChinese) => "简体中文",
            Self::Language(Language::English) => "English",
            Self::PasteAutomatically => strings.paste_automatically,
            Self::PastePlainByDefault => strings.paste_plain_by_default,
            Self::Search(SearchMode::Fuzzy) => strings.search_fuzzy,
            Self::Search(SearchMode::Exact) => strings.search_exact,
            Self::Search(SearchMode::Regex) => strings.search_regex,
            Self::Search(SearchMode::Mixed) => strings.search_mixed,
            Self::Shortcut(text) => {
                let keys = HotKey::parse(text).map_or_else(|| text.to_owned(), HotKey::label);
                return format!("{}: {keys}", strings.shortcut);
            }
        };
        fixed.to_owned()
    }

    /// Whether a separator goes before this entry (the first of a new group).
    #[must_use]
    pub fn starts_group(self) -> bool {
        matches!(
            self,
            Self::PasteAutomatically | Self::Search(SearchMode::Fuzzy)
        ) || self == Self::Shortcut(SHORTCUTS[0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keystore::MemoryKeystore;
    use std::sync::Arc;

    fn settings() -> Settings {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_string_lossy().into_owned();
        let engine =
            cy_ffi::SupercyEngine::open(path, Arc::new(MemoryKeystore::default()), 1).unwrap();
        engine.settings().unwrap()
    }

    #[test]
    fn choices_select_or_flip_and_are_ticked() {
        let start = settings();
        let chinese = Preference::Language(Language::SimplifiedChinese).applied(&start);
        assert!(Preference::Language(Language::SimplifiedChinese).is_on(&chinese));
        assert!(!Preference::Language(Language::System).is_on(&chinese));
        let flipped = Preference::PasteAutomatically.applied(&start);
        assert_eq!(flipped.paste_automatically, !start.paste_automatically);
        assert_eq!(
            Preference::PasteAutomatically
                .applied(&flipped)
                .paste_automatically,
            start.paste_automatically
        );
        let exact = Preference::Search(SearchMode::Exact).applied(&start);
        assert!(Preference::Search(SearchMode::Exact).is_on(&exact));
        assert_eq!(
            exact.history_shortcut, start.history_shortcut,
            "nothing else changes"
        );
        let alt = Preference::Shortcut("opt+v").applied(&start);
        assert!(Preference::Shortcut("OPT+V").is_on(&alt));
        assert!(!Preference::Shortcut(SHORTCUTS[0]).is_on(&alt));
    }

    #[test]
    fn the_menu_ticks_the_shortcut_in_use() {
        let start = settings();
        let chosen = Preference::Shortcut(SHORTCUTS[0]).applied(&start);
        let fallback = HotKey::parse(SHORTCUTS[1]);
        assert!(!Preference::Shortcut(SHORTCUTS[0]).is_ticked(&chosen, fallback));
        assert!(Preference::Shortcut(SHORTCUTS[1]).is_ticked(&chosen, fallback));
        assert!(
            ALL.iter()
                .filter(|p| matches!(p, Preference::Shortcut(_)))
                .all(|p| !p.is_ticked(&chosen, None)),
            "none is ticked when no shortcut could be registered"
        );
        let exact = Preference::Search(SearchMode::Exact).applied(&start);
        assert!(Preference::Search(SearchMode::Exact).is_ticked(&exact, None));
    }

    #[test]
    fn every_entry_has_a_label_in_both_languages() {
        for strings in [
            Strings::for_language(Language::English, false),
            Strings::for_language(Language::SimplifiedChinese, false),
        ] {
            for preference in ALL {
                assert!(!preference.label(strings).is_empty());
            }
        }
        assert_eq!(ALL.iter().filter(|p| p.starts_group()).count(), 3);
        let english = Strings::for_language(Language::English, false);
        assert_eq!(
            Preference::Shortcut("ctrl+opt+v").label(english),
            "Shortcut: Ctrl+Alt+V"
        );
        for text in SHORTCUTS {
            assert!(HotKey::parse(text).is_some(), "{text} is a valid shortcut");
        }
    }
}
