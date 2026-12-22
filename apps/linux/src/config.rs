//! The Linux shell's own preferences, in `$XDG_CONFIG_HOME/supercy/preferences.conf`: what
//! the core does not keep in its settings. One `key = value` per line; `#` starts a comment.
//! Everything shared with the other platforms (language, search, shortcut, paste behaviour) is
//! in the core's settings and changed from the tray menu.

use crate::input::keysym;

/// The file's name in the config folder.
pub const FILE_NAME: &str = "preferences.conf";

/// The keys pressed to paste into the window in front.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PasteKeys {
    /// Ctrl+V, which most apps use.
    #[default]
    CtrlV,
    /// Ctrl+Shift+V, which terminals use.
    CtrlShiftV,
    /// Shift+Insert.
    ShiftInsert,
}

impl PasteKeys {
    /// The value as written in the file.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::CtrlV => "ctrl+v",
            Self::CtrlShiftV => "ctrl+shift+v",
            Self::ShiftInsert => "shift+insert",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        [Self::CtrlV, Self::CtrlShiftV, Self::ShiftInsert]
            .into_iter()
            .find(|keys| keys.name().eq_ignore_ascii_case(value))
    }

    /// The modifier keys held, then the key pressed, as X11 key symbols.
    #[must_use]
    pub fn keysyms(self) -> (&'static [u32], u32) {
        match self {
            Self::CtrlV => (&[keysym::CONTROL_L], keysym::V),
            Self::CtrlShiftV => (&[keysym::CONTROL_L, keysym::SHIFT_L], keysym::V),
            Self::ShiftInsert => (&[keysym::SHIFT_L], keysym::INSERT),
        }
    }
}

/// The shell's preferences.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Config {
    /// The keys that paste.
    pub paste_keys: PasteKeys,
}

impl Config {
    /// The preferences in a file's text; unknown keys and bad values keep the defaults.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let mut config = Self::default();
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or_default().trim();
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            if key.trim() == "paste_keys"
                && let Some(keys) = PasteKeys::parse(value.trim())
            {
                config.paste_keys = keys;
            }
        }
        config
    }
}

/// The file written when there is none: the defaults, explained.
#[must_use]
pub fn template() -> String {
    format!(
        "# Supercy for Linux: preferences of the Linux shell.\n\
         # Everything else is in the tray menu.\n\
         \n\
         # The keys pressed to paste into the window in front: ctrl+v (most apps),\n\
         # ctrl+shift+v (terminals) or shift+insert.\n\
         paste_keys = {}\n",
        PasteKeys::default().name()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_template_reads_as_the_defaults() {
        assert_eq!(Config::parse(&template()), Config::default());
        assert_eq!(Config::default().paste_keys, PasteKeys::CtrlV);
    }

    #[test]
    fn values_are_read_with_comments_and_spaces() {
        let config = Config::parse("# x\n  paste_keys =  CTRL+SHIFT+V  # terminals\nother = 1\n");
        assert_eq!(config.paste_keys, PasteKeys::CtrlShiftV);
        let insert = Config::parse("paste_keys=shift+insert");
        assert_eq!(insert.paste_keys, PasteKeys::ShiftInsert);
        assert_eq!(
            Config::parse("paste_keys = alt+v\nbroken line").paste_keys,
            PasteKeys::CtrlV,
            "a bad value keeps the default"
        );
    }

    #[test]
    fn paste_keys_name_their_key_symbols() {
        assert_eq!(
            PasteKeys::CtrlShiftV.keysyms(),
            (&[keysym::CONTROL_L, keysym::SHIFT_L][..], keysym::V)
        );
        assert_eq!(PasteKeys::ShiftInsert.keysyms().1, keysym::INSERT);
    }
}
