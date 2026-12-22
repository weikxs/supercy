//! The core settings the tray's Preferences menu changes, and what each choice does to them
//! (the same entries as on Windows).

use cy_ffi::{Language, SearchMode, Settings};

use crate::input::HotKey;
use crate::strings::Strings;

/// One entry of the Preferences menu.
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

/// Shortcuts offered for the history: Super+Shift+V (the default on every platform),
/// Ctrl+Alt+V, Ctrl+Shift+Space, Alt+V.
pub const SHORTCUTS: [&str; 4] = ["shift+cmd+v", "ctrl+opt+v", "ctrl+shift+space", "opt+v"];

/// The languages offered, in menu order.
pub const LANGUAGES: [Language; 3] = [
    Language::System,
    Language::SimplifiedChinese,
    Language::English,
];

/// The search modes offered, in menu order.
pub const SEARCH_MODES: [SearchMode; 4] = [
    SearchMode::Fuzzy,
    SearchMode::Exact,
    SearchMode::Regex,
    SearchMode::Mixed,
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
                return HotKey::parse(text).map_or_else(|| text.to_owned(), HotKey::label);
            }
        };
        fixed.to_owned()
    }
}

/// The index of the selected entry among `choices` (0 when none is selected).
#[must_use]
pub fn selected(choices: &[Preference], settings: &Settings) -> usize {
    choices
        .iter()
        .position(|choice| choice.is_on(settings))
        .unwrap_or(0)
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
        let plain = Preference::PastePlainByDefault.applied(&start);
        assert_eq!(plain.paste_plain_by_default, !start.paste_plain_by_default);
        assert!(Preference::PastePlainByDefault.is_on(&plain) != start.paste_plain_by_default);
        let exact = Preference::Search(SearchMode::Exact).applied(&start);
        assert!(Preference::Search(SearchMode::Exact).is_on(&exact));
        assert_eq!(exact.history_shortcut, start.history_shortcut);
        let alt = Preference::Shortcut("opt+v").applied(&start);
        assert!(Preference::Shortcut("OPT+V").is_on(&alt));
        assert!(!Preference::Shortcut(SHORTCUTS[0]).is_on(&alt));
    }

    #[test]
    fn the_default_shortcut_is_the_first_offered() {
        let start = settings();
        let shortcuts = SHORTCUTS.map(Preference::Shortcut);
        assert_eq!(selected(&shortcuts, &start), 0);
        let alt = Preference::Shortcut("opt+v").applied(&start);
        assert_eq!(selected(&shortcuts, &alt), 3);
        let modes = SEARCH_MODES.map(Preference::Search);
        let regex = Preference::Search(SearchMode::Regex).applied(&start);
        assert_eq!(selected(&modes, &regex), 2);
    }

    #[test]
    fn every_entry_has_a_label_in_both_languages() {
        for strings in [
            Strings::for_language(Language::English, false),
            Strings::for_language(Language::SimplifiedChinese, false),
        ] {
            let entries = LANGUAGES
                .map(Preference::Language)
                .into_iter()
                .chain(SEARCH_MODES.map(Preference::Search))
                .chain(SHORTCUTS.map(Preference::Shortcut))
                .chain([
                    Preference::PasteAutomatically,
                    Preference::PastePlainByDefault,
                ]);
            for preference in entries {
                assert!(!preference.label(strings).is_empty());
            }
        }
        let english = Strings::for_language(Language::English, false);
        assert_eq!(
            Preference::Shortcut("ctrl+opt+v").label(english),
            "Ctrl+Alt+V"
        );
        assert_eq!(Preference::Shortcut("bad").label(english), "bad");
        for text in SHORTCUTS {
            assert!(HotKey::parse(text).is_some(), "{text} is a valid shortcut");
        }
    }
}
