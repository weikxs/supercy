//! Keys: the global shortcut from the settings, the keys of the history window, and the key
//! symbols the shell presses to paste.
//!
//! Shortcuts are stored as text shared with macOS and Windows (`shift+cmd+v`). On Linux `cmd`
//! is the Super (logo) key and `opt` is Alt, so the default opens the history with
//! Super+Shift+V. Key symbols are X11's, which GTK's key values are too.

/// X11 modifier masks.
pub mod mask {
    /// Shift.
    pub const SHIFT: u16 = 1;
    /// Caps Lock.
    pub const LOCK: u16 = 1 << 1;
    /// Ctrl.
    pub const CONTROL: u16 = 1 << 2;
    /// Alt (`Mod1`).
    pub const ALT: u16 = 1 << 3;
    /// Num Lock (`Mod2` on every common keyboard map).
    pub const NUM_LOCK: u16 = 1 << 4;
    /// Super, the logo key (`Mod4`).
    pub const SUPER: u16 = 1 << 6;
    /// The modifiers a shortcut is made of; locks are not.
    pub const SHORTCUT: u16 = SHIFT | CONTROL | ALT | SUPER;
}

/// X11 key symbols the shell uses.
pub mod keysym {
    /// Space.
    pub const SPACE: u32 = 0x20;
    /// The digit 1; 2 to 9 follow.
    pub const ONE: u32 = 0x31;
    /// `` ` ``.
    pub const GRAVE: u32 = 0x60;
    /// `[`.
    pub const BRACKET_LEFT: u32 = 0x5b;
    /// `]`.
    pub const BRACKET_RIGHT: u32 = 0x5d;
    /// The letter `a`; the other letters follow.
    pub const A: u32 = 0x61;
    /// The letter `c`.
    pub const C: u32 = 0x63;
    /// The letter `d`.
    pub const D: u32 = 0x64;
    /// The letter `e`.
    pub const E: u32 = 0x65;
    /// The letter `i`.
    pub const I: u32 = 0x69;
    /// The letter `p`.
    pub const P: u32 = 0x70;
    /// The letter `s`.
    pub const S: u32 = 0x73;
    /// The letter `t`.
    pub const T: u32 = 0x74;
    /// The letter `v`.
    pub const V: u32 = 0x76;
    /// The letter `y`.
    pub const Y: u32 = 0x79;
    /// The letter `z`.
    pub const Z: u32 = 0x7a;
    /// Backspace.
    pub const BACKSPACE: u32 = 0xff08;
    /// Return.
    pub const RETURN: u32 = 0xff0d;
    /// Escape.
    pub const ESCAPE: u32 = 0xff1b;
    /// Arrow up.
    pub const UP: u32 = 0xff52;
    /// Arrow down.
    pub const DOWN: u32 = 0xff54;
    /// Page up.
    pub const PAGE_UP: u32 = 0xff55;
    /// Page down.
    pub const PAGE_DOWN: u32 = 0xff56;
    /// Insert.
    pub const INSERT: u32 = 0xff63;
    /// Enter on the keypad.
    pub const KP_ENTER: u32 = 0xff8d;
    /// F1; F2 to F12 follow.
    pub const F1: u32 = 0xffbe;
    /// The left Shift key.
    pub const SHIFT_L: u32 = 0xffe1;
    /// The left Ctrl key.
    pub const CONTROL_L: u32 = 0xffe3;
    /// Delete.
    pub const DELETE: u32 = 0xffff;
}

/// A global shortcut to grab on the X server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotKey {
    /// `mask` flags, only those of [`mask::SHORTCUT`].
    pub modifiers: u16,
    /// The key symbol.
    pub keysym: u32,
}

impl HotKey {
    /// Parses `shift+cmd+v`; `None` without a modifier or with an unknown key.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let lower = text.to_ascii_lowercase();
        let mut parts: Vec<&str> = lower.split('+').map(str::trim).collect();
        let keysym = key_symbol(parts.pop()?)?;
        let mut modifiers = 0;
        for part in parts {
            modifiers |= match part {
                "cmd" | "super" | "win" => mask::SUPER,
                "ctrl" => mask::CONTROL,
                "opt" | "alt" => mask::ALT,
                "shift" => mask::SHIFT,
                _ => return None,
            };
        }
        (modifiers != 0).then_some(Self { modifiers, keysym })
    }

    /// The shortcut as people read it on Linux: `Shift+Super+V`.
    #[must_use]
    pub fn label(self) -> String {
        let mut parts = Vec::new();
        for (flag, name) in [
            (mask::CONTROL, "Ctrl"),
            (mask::ALT, "Alt"),
            (mask::SHIFT, "Shift"),
            (mask::SUPER, "Super"),
        ] {
            if self.modifiers & flag != 0 {
                parts.push(name.to_owned());
            }
        }
        parts.push(key_name(self.keysym));
        parts.join("+")
    }

    /// The modifier masks to grab: the shortcut with and without Caps Lock and Num Lock, since
    /// the X server matches the lock keys too.
    #[must_use]
    pub fn grab_masks(self) -> [u16; 4] {
        let base = self.modifiers;
        [
            base,
            base | mask::LOCK,
            base | mask::NUM_LOCK,
            base | mask::LOCK | mask::NUM_LOCK,
        ]
    }

    /// Whether a key event's modifier `state` is this shortcut's (locks ignored).
    #[must_use]
    pub fn matches_state(self, state: u16) -> bool {
        state & mask::SHORTCUT == self.modifiers
    }
}

/// Used when the shortcut in the settings is taken by another app.
pub const FALLBACK_SHORTCUT: HotKey = HotKey {
    modifiers: mask::CONTROL | mask::ALT,
    keysym: keysym::V,
};

/// Takes screenshots when the one in the settings is taken or is still the macOS default (as on
/// Windows, where Win+Shift+2 belongs to the taskbar; Super+number is the dock's on many Linux
/// desktops).
pub const FALLBACK_CAPTURE_SHORTCUT: HotKey = HotKey {
    modifiers: mask::CONTROL | mask::ALT,
    keysym: keysym::A,
};

/// The macOS default screenshot shortcut, which the settings hold until it is changed.
const MAC_CAPTURE_SHORTCUT: &str = "shift+cmd+2";

/// The screenshot shortcut for the settings' `capture_shortcut`: that one, unless it is the
/// macOS default or cannot be read, else Ctrl+Alt+A.
#[must_use]
pub fn capture_shortcut(setting: &str) -> HotKey {
    if setting.eq_ignore_ascii_case(MAC_CAPTURE_SHORTCUT) {
        return FALLBACK_CAPTURE_SHORTCUT;
    }
    HotKey::parse(setting).unwrap_or(FALLBACK_CAPTURE_SHORTCUT)
}

fn key_symbol(key: &str) -> Option<u32> {
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphanumeric() => Some(u32::from(c.to_ascii_lowercase())),
        (Some('`'), None) => Some(keysym::GRAVE),
        _ if key == "space" => Some(keysym::SPACE),
        _ => key
            .strip_prefix('f')
            .and_then(|n| n.parse::<u32>().ok())
            .filter(|n| (1..=12).contains(n))
            .map(|n| keysym::F1 + n - 1),
    }
}

fn key_name(keysym: u32) -> String {
    match keysym {
        keysym::SPACE => "Space".to_owned(),
        keysym::GRAVE => "`".to_owned(),
        key if (keysym::F1..keysym::F1 + 12).contains(&key) => format!("F{}", key - keysym::F1 + 1),
        key => char::from_u32(key)
            .filter(char::is_ascii_alphanumeric)
            .map_or_else(
                || format!("#{key:x}"),
                |c| c.to_ascii_uppercase().to_string(),
            ),
    }
}

/// The key code that types `wanted`, from the server's keyboard map: `keysyms` holds
/// `per_keycode` symbols for each key code from `min_keycode` on.
#[must_use]
pub fn keycode_of(wanted: u32, min_keycode: u8, per_keycode: u8, keysyms: &[u32]) -> Option<u8> {
    let per_keycode = usize::from(per_keycode);
    if per_keycode == 0 {
        return None;
    }
    // The unshifted symbol first, so `v` is found on its own key rather than on another map.
    (0..per_keycode).find_map(|column| {
        keysyms
            .chunks(per_keycode)
            .position(|symbols| symbols.get(column) == Some(&wanted))
            .and_then(|index| u8::try_from(index).ok())
            .and_then(|index| min_keycode.checked_add(index))
    })
}

/// A key going down or up, for typing a shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stroke {
    /// The key with this code goes down.
    Down(u8),
    /// The key with this code comes up.
    Up(u8),
}

/// Types the shortcut `codes` (modifiers first) with `send`: presses them in order, stopping at
/// the first one the server refuses, then releases every key in reverse order even after a
/// failure, so no modifier stays held. True when every stroke was sent.
#[must_use]
pub fn type_keys(codes: &[u8], mut send: impl FnMut(Stroke) -> bool) -> bool {
    let pressed = codes
        .iter()
        .take_while(|code| send(Stroke::Down(**code)))
        .count();
    // Counted, not `all()`: that would stop at the first refusal and leave keys held.
    let refused_releases = codes
        .iter()
        .rev()
        .filter(|code| !send(Stroke::Up(**code)))
        .count();
    pressed == codes.len() && refused_releases == 0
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
    /// Add the selected text to a snippet group.
    AddToSnippets,
    /// Stop recording copies from the app the selected item came from.
    IgnoreSource,
    /// List the next of the history and the snippet groups.
    NextSource,
    /// List the previous of the history and the snippet groups.
    PreviousSource,
    /// Pin the selected image to the screen.
    PinToScreen,
    /// Annotate the selected image.
    Edit,
    /// Copy the text in the selected image (not available on Linux: the window says so).
    CopyText,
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

/// The command for the key symbol `key`, or `None` for typing (it goes to the search field).
/// The same keys as on Windows.
#[must_use]
pub fn command(key: u32, held: Held) -> Option<Command> {
    let Held { ctrl, shift, alt } = held;
    // Shift turns letters into capitals; the command is the same.
    let key = if (0x41..=0x5a).contains(&key) {
        key + 0x20
    } else {
        key
    };
    match key {
        keysym::UP => Some(Command::Up),
        keysym::DOWN => Some(Command::Down),
        keysym::PAGE_UP => Some(Command::PageUp),
        keysym::PAGE_DOWN => Some(Command::PageDown),
        keysym::RETURN | keysym::KP_ENTER => Some(Command::Choose {
            plain: shift,
            copy_only: ctrl,
        }),
        keysym::ESCAPE => Some(Command::Close),
        keysym::DELETE | keysym::BACKSPACE if alt || (ctrl && key == keysym::DELETE) => {
            Some(Command::Delete)
        }
        keysym::P if alt => Some(Command::TogglePin),
        keysym::D if alt => Some(Command::AddToSnippets),
        keysym::I if alt => Some(Command::IgnoreSource),
        keysym::T if alt => Some(Command::PinToScreen),
        keysym::C if ctrl && shift => Some(Command::CopyText),
        keysym::E if ctrl => Some(Command::Edit),
        keysym::BRACKET_RIGHT if ctrl => Some(Command::NextSource),
        keysym::BRACKET_LEFT if ctrl => Some(Command::PreviousSource),
        key if ctrl && (keysym::ONE..keysym::ONE + 9).contains(&key) => {
            usize::try_from(key - keysym::ONE + 1)
                .ok()
                .map(Command::Number)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_shortcuts_become_x11_hot_keys() {
        let default = HotKey::parse("shift+cmd+v").unwrap();
        assert_eq!(
            default,
            HotKey {
                modifiers: mask::SHIFT | mask::SUPER,
                keysym: keysym::V
            }
        );
        assert_eq!(default.label(), "Shift+Super+V");
        assert_eq!(
            HotKey::parse("ctrl+opt+f5").map(HotKey::label).as_deref(),
            Some("Ctrl+Alt+F5")
        );
        assert_eq!(
            HotKey::parse("ctrl+shift+space").map(|k| k.keysym),
            Some(keysym::SPACE)
        );
        assert_eq!(
            HotKey::parse("ctrl+`").map(HotKey::label).as_deref(),
            Some("Ctrl+`")
        );
        assert_eq!(HotKey::parse("SHIFT+CMD+2").map(|k| k.keysym), Some(0x32));
        assert_eq!(FALLBACK_SHORTCUT.label(), "Ctrl+Alt+V");
        assert_eq!(
            HotKey {
                modifiers: mask::ALT,
                keysym: 0xffff
            }
            .label(),
            "Alt+#ffff"
        );
    }

    #[test]
    fn the_screenshot_shortcut_avoids_the_macos_default() {
        assert_eq!(capture_shortcut("shift+cmd+2"), FALLBACK_CAPTURE_SHORTCUT);
        assert_eq!(
            capture_shortcut("not a shortcut"),
            FALLBACK_CAPTURE_SHORTCUT
        );
        assert_eq!(FALLBACK_CAPTURE_SHORTCUT.label(), "Ctrl+Alt+A");
        assert_eq!(capture_shortcut("ctrl+shift+f2").label(), "Ctrl+Shift+F2");
    }

    #[test]
    fn shortcuts_need_a_modifier_and_a_known_key() {
        for text in ["v", "", "shift+", "hyper+v", "ctrl+f13", "ctrl+enter"] {
            assert_eq!(HotKey::parse(text), None, "{text}");
        }
    }

    #[test]
    fn grabs_cover_the_lock_keys_and_events_match_without_them() {
        let key = HotKey::parse("ctrl+opt+v").unwrap();
        let masks = key.grab_masks();
        assert_eq!(masks[0], mask::CONTROL | mask::ALT);
        assert!(masks.iter().all(|m| m & key.modifiers == key.modifiers));
        assert_eq!(masks[3], key.modifiers | mask::LOCK | mask::NUM_LOCK);
        assert!(key.matches_state(key.modifiers | mask::NUM_LOCK | mask::LOCK));
        assert!(!key.matches_state(key.modifiers | mask::SHIFT));
        assert!(!key.matches_state(mask::CONTROL));
    }

    #[test]
    fn key_codes_are_found_in_the_keyboard_map() {
        // Key codes 8 to 11, two symbols each: a/A, v/V, 1/!, Ctrl.
        let map = [
            keysym::A,
            0x41,
            keysym::V,
            0x56,
            keysym::ONE,
            0x21,
            keysym::CONTROL_L,
            0,
        ];
        assert_eq!(keycode_of(keysym::V, 8, 2, &map), Some(9));
        assert_eq!(keycode_of(keysym::CONTROL_L, 8, 2, &map), Some(11));
        assert_eq!(keycode_of(0x21, 8, 2, &map), Some(10), "a shifted symbol");
        assert_eq!(keycode_of(keysym::Z, 8, 2, &map), None);
        assert_eq!(keycode_of(keysym::V, 8, 0, &map), None);
        assert_eq!(
            keycode_of(keysym::V, 255, 2, &map),
            None,
            "past the last code"
        );
    }

    #[test]
    fn typing_keys_releases_every_key_after_a_failure() {
        let mut sent = Vec::new();
        assert!(type_keys(&[37, 50, 55], |stroke| {
            sent.push(stroke);
            true
        }));
        assert_eq!(
            sent,
            [
                Stroke::Down(37),
                Stroke::Down(50),
                Stroke::Down(55),
                Stroke::Up(55),
                Stroke::Up(50),
                Stroke::Up(37),
            ]
        );

        // The second press is refused: the key is not pressed, yet all keys come up.
        let mut sent = Vec::new();
        assert!(!type_keys(&[37, 50, 55], |stroke| {
            sent.push(stroke);
            stroke != Stroke::Down(50)
        }));
        assert_eq!(
            sent,
            [
                Stroke::Down(37),
                Stroke::Down(50),
                Stroke::Up(55),
                Stroke::Up(50),
                Stroke::Up(37),
            ]
        );

        // A refused release does not stop the others.
        let mut sent = Vec::new();
        assert!(!type_keys(&[37, 55], |stroke| {
            sent.push(stroke);
            stroke != Stroke::Up(55)
        }));
        assert_eq!(
            sent,
            [
                Stroke::Down(37),
                Stroke::Down(55),
                Stroke::Up(55),
                Stroke::Up(37),
            ]
        );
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
            command(keysym::RETURN, none),
            Some(Command::Choose {
                plain: false,
                copy_only: false
            })
        );
        assert_eq!(
            command(keysym::KP_ENTER, shift),
            Some(Command::Choose {
                plain: true,
                copy_only: false
            })
        );
        assert_eq!(
            command(keysym::RETURN, ctrl),
            Some(Command::Choose {
                plain: false,
                copy_only: true
            })
        );
        assert_eq!(command(keysym::ONE + 2, ctrl), Some(Command::Number(3)));
        assert_eq!(
            command(keysym::ONE + 2, none),
            None,
            "typing a digit searches"
        );
        assert_eq!(
            command(keysym::DELETE, none),
            None,
            "Delete edits the search"
        );
        assert_eq!(command(keysym::DELETE, ctrl), Some(Command::Delete));
        assert_eq!(command(keysym::BACKSPACE, alt), Some(Command::Delete));
        assert_eq!(command(keysym::BACKSPACE, ctrl), None);
        assert_eq!(command(keysym::P, alt), Some(Command::TogglePin));
        assert_eq!(
            command(
                0x50,
                Held {
                    alt: true,
                    shift: true,
                    ctrl: false
                }
            ),
            Some(Command::TogglePin)
        );
        assert_eq!(command(keysym::P, none), None);
        assert_eq!(command(keysym::D, alt), Some(Command::AddToSnippets));
        assert_eq!(
            command(0x44, alt),
            Some(Command::AddToSnippets),
            "with Shift"
        );
        assert_eq!(command(keysym::D, none), None, "typing a d searches");
        assert_eq!(command(keysym::I, alt), Some(Command::IgnoreSource));
        assert_eq!(command(keysym::T, alt), Some(Command::PinToScreen));
        assert_eq!(command(keysym::T, none), None, "typing a t searches");
        assert_eq!(command(keysym::E, ctrl), Some(Command::Edit));
        assert_eq!(
            command(
                0x43,
                Held {
                    ctrl: true,
                    shift: true,
                    alt: false
                }
            ),
            Some(Command::CopyText)
        );
        assert_eq!(
            command(keysym::C, ctrl),
            None,
            "Ctrl+C copies in the search field"
        );
        assert_eq!(
            command(keysym::BRACKET_RIGHT, ctrl),
            Some(Command::NextSource)
        );
        assert_eq!(
            command(keysym::BRACKET_LEFT, ctrl),
            Some(Command::PreviousSource)
        );
        assert_eq!(command(keysym::BRACKET_RIGHT, none), None);
        assert_eq!(command(keysym::ESCAPE, none), Some(Command::Close));
        assert_eq!(command(keysym::PAGE_DOWN, none), Some(Command::PageDown));
        assert_eq!(command(keysym::PAGE_UP, none), Some(Command::PageUp));
        assert_eq!(command(keysym::UP, none), Some(Command::Up));
        assert_eq!(command(keysym::DOWN, none), Some(Command::Down));
    }
}
