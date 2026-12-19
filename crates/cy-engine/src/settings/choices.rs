//! The settings that pick one of several choices, in their stored form.

use cy_search::MatchMode;
use serde::{Deserialize, Serialize};

/// How search matches (stored form of [`MatchMode`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SearchModeSetting {
    /// Characters in order, gaps allowed; pinyin included.
    #[default]
    Fuzzy,
    /// Substring.
    Exact,
    /// Regular expression.
    Regex,
    /// Exact, else regular expression, else fuzzy.
    Mixed,
}

impl From<SearchModeSetting> for MatchMode {
    fn from(mode: SearchModeSetting) -> Self {
        match mode {
            SearchModeSetting::Fuzzy => Self::Fuzzy,
            SearchModeSetting::Exact => Self::Exact,
            SearchModeSetting::Regex => Self::Regex,
            SearchModeSetting::Mixed => Self::Mixed,
        }
    }
}

/// How unpinned items are sorted (stored form of [`SortOrder`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SortSetting {
    /// Most recently used first.
    #[default]
    LastUsed,
    /// Most recently first copied first.
    FirstCopied,
    /// Most often copied first.
    CopyCount,
}

/// Where pinned items go (stored form of [`PinPosition`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PinPositionSetting {
    /// Above the other items.
    #[default]
    Top,
    /// Below the other items.
    Bottom,
}

/// Where the history opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PopupPosition {
    /// At the mouse pointer.
    #[default]
    Cursor,
    /// Below the menu bar icon.
    MenuIcon,
    /// In the middle of the screen.
    ScreenCenter,
    /// Where it was last time.
    LastPosition,
}

/// The menu bar icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MenuIcon {
    /// A clipboard.
    #[default]
    Clipboard,
    /// A paper clip.
    Paperclip,
    /// Scissors.
    Scissors,
    /// A stack of pages.
    Stack,
}

/// What ⏎ does after choosing a screenshot area (FR-10.11); the action bar offers the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CaptureDefault {
    /// Copy it (and record it in the history).
    #[default]
    Copy,
    /// Open it in the annotation editor.
    Annotate,
    /// Pin it to the screen.
    Pin,
}

/// The interface language.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Language {
    /// The system language when it is Chinese or English, otherwise English.
    #[default]
    System,
    /// Simplified Chinese.
    SimplifiedChinese,
    /// English.
    English,
}
