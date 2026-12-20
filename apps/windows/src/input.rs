//! Keys: the global shortcut from the settings, and the keys of the history window.
//!
//! Shortcuts are stored as text shared with macOS (`shift+cmd+v`). On Windows `cmd` is the
//! Windows logo key and `opt` is Alt, so the default opens the history with Win+Shift+V.

/// Modifier flags of `RegisterHotKey`.
pub mod modifier {
    /// Alt.
    pub const ALT: u32 = 0x1;
    /// Ctrl.
    pub const CONTROL: u32 = 0x2;
    /// Shift.
    pub const SHIFT: u32 = 0x4;
    /// The Windows logo key.
    pub const WIN: u32 = 0x8;
    /// Holding the keys down does not repeat the shortcut.
    pub const NO_REPEAT: u32 = 0x4000;
}

/// Virtual-key codes the history window uses.
pub mod vk {
    /// Backspace.
    pub const BACK: u32 = 0x08;
    /// Return.
    pub const RETURN: u32 = 0x0D;
    /// Escape.
    pub const ESCAPE: u32 = 0x1B;
    /// Page up.
    pub const PRIOR: u32 = 0x21;
    /// Page down.
    pub const NEXT: u32 = 0x22;
    /// Arrow up.
    pub const UP: u32 = 0x26;
    /// Arrow down.
    pub const DOWN: u32 = 0x28;
    /// Delete.
    pub const DELETE: u32 = 0x2E;
    /// The `1` key; `2`–`9` follow.
    pub const ONE: u32 = 0x31;
    /// The `P` key.
    pub const P: u32 = 0x50;
    /// The `T` key.
    pub const T: u32 = 0x54;
    /// The `D` key.
    pub const D: u32 = 0x44;
    /// The `C` key.
    pub const C: u32 = 0x43;
    /// The `E` key.
    pub const E: u32 = 0x45;
    /// The `I` key.
    pub const I: u32 = 0x49;
    /// `[` on a US keyboard (`VK_OEM_4`).
    pub const OPEN_BRACKET: u32 = 0xDB;
    /// `]` on a US keyboard (`VK_OEM_6`).
    pub const CLOSE_BRACKET: u32 = 0xDD;
    /// The `V` key.
    pub const V: u32 = 0x56;
}

/// A global shortcut for `RegisterHotKey`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotKey {
    /// `modifier` flags (without [`modifier::NO_REPEAT`]).
    pub modifiers: u32,
    /// The virtual-key code.
    pub key: u32,
}

impl HotKey {
    /// Parses `shift+cmd+v`; `None` without a modifier or with an unknown key.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let lower = text.to_ascii_lowercase();
        let mut parts: Vec<&str> = lower.split('+').map(str::trim).collect();
        let key = key_code(parts.pop()?)?;
        let mut modifiers = 0;
        for part in parts {
            modifiers |= match part {
                "cmd" | "win" => modifier::WIN,
                "ctrl" => modifier::CONTROL,
                "opt" | "alt" => modifier::ALT,
                "shift" => modifier::SHIFT,
                _ => return None,
            };
        }
        (modifiers != 0).then_some(Self { modifiers, key })
    }

    /// The shortcut as people read it on Windows: `Win+Shift+V`.
    #[must_use]
    pub fn label(self) -> String {
        let mut parts = Vec::new();
        for (flag, name) in [
            (modifier::CONTROL, "Ctrl"),
            (modifier::ALT, "Alt"),
            (modifier::SHIFT, "Shift"),
            (modifier::WIN, "Win"),
        ] {
            if self.modifiers & flag != 0 {
                parts.push(name.to_owned());
            }
        }
        parts.push(key_name(self.key));
        parts.join("+")
    }
}

/// Used for screenshots when the shortcut in the settings is taken by another app.
pub const FALLBACK_CAPTURE_SHORTCUT: HotKey = HotKey {
    modifiers: modifier::CONTROL | modifier::ALT,
    key: 0x41,
};

/// Used when the shortcut in the settings is taken by another app.
pub const FALLBACK_SHORTCUT: HotKey = HotKey {
    modifiers: modifier::CONTROL | modifier::ALT,
    key: vk::V,
};

fn key_code(key: &str) -> Option<u32> {
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphanumeric() => Some(u32::from(c.to_ascii_uppercase())),
        (Some('`'), None) => Some(0xC0),
        _ if key == "space" => Some(0x20),
        _ => key
            .strip_prefix('f')
            .and_then(|n| n.parse::<u32>().ok())
            .filter(|n| (1..=12).contains(n))
            .map(|n| 0x6F + n),
    }
}

fn key_name(key: u32) -> String {
    match key {
        0x20 => "Space".to_owned(),
        0xC0 => "`".to_owned(),
        0x70..=0x7B => format!("F{}", key - 0x6F),
        _ => char::from_u32(key).map_or_else(|| format!("#{key}"), |c| c.to_string()),
    }
}

/// What a key does in the history window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Select the row above.
    Up,
    /// Select the row below.
    Down,
    /// Move a page up.
    PageUp,
    /// Move a page down.
    PageDown,
    /// Paste the selected item; `plain` drops formatting, `copy_only` does not paste.
    Choose {
        /// Paste as plain text.
        plain: bool,
        /// Only copy.
        copy_only: bool,
    },
    /// Paste the n-th row (Ctrl+1 to Ctrl+9).
    Number(usize),
    /// Pin or unpin the selected item.
    TogglePin,
    /// Show the selected image on the screen, above other windows.
    PinToScreen,
    /// Add the selected text to a snippet group.
    AddToSnippets,
    /// Copy the text in the selected image.
    CopyText,
    /// Annotate the selected image.
    Edit,
    /// Stop recording copies from the app the selected item came from.
    IgnoreSource,
    /// List the next of the history and the snippet groups.
    NextSource,
    /// List the previous of the history and the snippet groups.
    PreviousSource,
    /// Delete the selected item.
    Delete,
    /// Close the window.
    Close,
}

/// Modifier keys held with a key in the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    /// Ctrl.
    pub ctrl: bool,
    /// Shift.
    pub shift: bool,
    /// Alt.
    pub alt: bool,
}

/// The command for `key`, or `None` for typing (it goes to the search field).
#[must_use]
pub fn command(key: u32, held: Held) -> Option<Command> {
    let Held { ctrl, shift, alt } = held;
    match key {
        vk::UP => Some(Command::Up),
        vk::DOWN => Some(Command::Down),
        vk::PRIOR => Some(Command::PageUp),
        vk::NEXT => Some(Command::PageDown),
        vk::RETURN => Some(Command::Choose {
            plain: shift,
            copy_only: ctrl,
        }),
        vk::ESCAPE => Some(Command::Close),
        key @ (vk::DELETE | vk::BACK) if alt || (ctrl && key == vk::DELETE) => {
            Some(Command::Delete)
        }
        vk::P if alt => Some(Command::TogglePin),
        vk::T if alt => Some(Command::PinToScreen),
        vk::D if alt => Some(Command::AddToSnippets),
        vk::C if ctrl && shift => Some(Command::CopyText),
        vk::E if ctrl => Some(Command::Edit),
        vk::I if alt => Some(Command::IgnoreSource),
        vk::CLOSE_BRACKET if ctrl => Some(Command::NextSource),
        vk::OPEN_BRACKET if ctrl => Some(Command::PreviousSource),
        key if ctrl && (vk::ONE..vk::ONE + 9).contains(&key) => {
            usize::try_from(key - vk::ONE + 1).ok().map(Command::Number)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_shortcuts_become_windows_hot_keys() {
        let default = HotKey::parse("shift+cmd+v").unwrap();
        assert_eq!(
            default,
            HotKey {
                modifiers: modifier::SHIFT | modifier::WIN,
                key: vk::V
            }
        );
        assert_eq!(default.label(), "Shift+Win+V");
        assert_eq!(
            HotKey::parse("ctrl+opt+f5").map(HotKey::label).as_deref(),
            Some("Ctrl+Alt+F5")
        );
        assert_eq!(HotKey::parse("ctrl+space").map(|k| k.key), Some(0x20));
        assert_eq!(
            HotKey::parse("ctrl+`").map(HotKey::label).as_deref(),
            Some("Ctrl+`")
        );
        assert_eq!(HotKey::parse("SHIFT+CMD+2").map(|k| k.key), Some(0x32));
        assert_eq!(FALLBACK_SHORTCUT.label(), "Ctrl+Alt+V");
        assert_eq!(FALLBACK_CAPTURE_SHORTCUT.label(), "Ctrl+Alt+A");
    }

    #[test]
    fn shortcuts_need_a_modifier_and_a_known_key() {
        for text in ["v", "", "shift+", "hyper+v", "ctrl+f13", "ctrl+enter"] {
            assert_eq!(HotKey::parse(text), None, "{text}");
        }
    }

    #[test]
    fn window_keys_map_to_commands() {
        let none = Held::default();
        let ctrl = Held { ctrl: true, ..none };
        let shift = Held {
            shift: true,
            ..none
        };
        let alt = Held { alt: true, ..none };
        assert_eq!(
            command(vk::RETURN, none),
            Some(Command::Choose {
                plain: false,
                copy_only: false
            })
        );
        assert_eq!(
            command(vk::RETURN, shift),
            Some(Command::Choose {
                plain: true,
                copy_only: false
            })
        );
        assert_eq!(
            command(vk::RETURN, ctrl),
            Some(Command::Choose {
                plain: false,
                copy_only: true
            })
        );
        assert_eq!(command(vk::ONE + 2, ctrl), Some(Command::Number(3)));
        assert_eq!(command(vk::ONE + 2, none), None, "typing a digit searches");
        assert_eq!(
            command(vk::DELETE, none),
            None,
            "Delete edits the search text"
        );
        assert_eq!(command(vk::BACK, alt), Some(Command::Delete));
        assert_eq!(command(vk::P, alt), Some(Command::TogglePin));
        assert_eq!(command(vk::T, alt), Some(Command::PinToScreen));
        assert_eq!(command(vk::D, alt), Some(Command::AddToSnippets));
        let ctrl_shift = Held {
            ctrl: true,
            shift: true,
            alt: false,
        };
        assert_eq!(command(vk::C, ctrl_shift), Some(Command::CopyText));
        assert_eq!(command(vk::E, ctrl), Some(Command::Edit));
        assert_eq!(command(vk::I, alt), Some(Command::IgnoreSource));
        assert_eq!(
            command(vk::C, ctrl),
            None,
            "Ctrl+C copies in the search field"
        );
        assert_eq!(command(vk::CLOSE_BRACKET, ctrl), Some(Command::NextSource));
        assert_eq!(
            command(vk::OPEN_BRACKET, ctrl),
            Some(Command::PreviousSource)
        );
        assert_eq!(command(vk::ESCAPE, none), Some(Command::Close));
        assert_eq!(command(vk::NEXT, none), Some(Command::PageDown));
    }
}
