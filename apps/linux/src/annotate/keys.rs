//! The editor's keys, as on Windows: the tool letters, Ctrl+Z / Ctrl+Shift+Z / Ctrl+Y, Ctrl+C
//! copy, Ctrl+S save, Alt+T pin, Delete or Backspace for the selected shape, Esc to close.

use super::Tool;
use crate::input::{Held, keysym};

/// What a key does in the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorKey {
    /// Choose a tool.
    Tool(Tool),
    /// Undo the last edit.
    Undo,
    /// Redo the edit undone last.
    Redo,
    /// The next colour (a button only).
    NextColor,
    /// The next line width (a button only).
    NextWidth,
    /// Copy the result and close.
    Copy,
    /// Save the result to a file.
    Save,
    /// Pin the result to the screen and close.
    Pin,
    /// Delete the selected shape.
    DeleteSelected,
    /// Close (asking first when there are edits).
    Close,
}

/// The editor's command for key symbol `key`, or `None` for other keys.
#[must_use]
pub fn editor_key(key: u32, held: Held) -> Option<EditorKey> {
    let Held { ctrl, shift, alt } = held;
    // Shift turns letters into capitals; the key is the same.
    let key = if (0x41..=0x5a).contains(&key) {
        key + 0x20
    } else {
        key
    };
    match key {
        keysym::ESCAPE => Some(EditorKey::Close),
        keysym::Z if ctrl && shift => Some(EditorKey::Redo),
        keysym::Z if ctrl => Some(EditorKey::Undo),
        keysym::Y if ctrl => Some(EditorKey::Redo),
        keysym::C if ctrl => Some(EditorKey::Copy),
        keysym::S if ctrl => Some(EditorKey::Save),
        keysym::T if alt => Some(EditorKey::Pin),
        keysym::DELETE | keysym::BACKSPACE if !ctrl && !alt => Some(EditorKey::DeleteSelected),
        letter if !ctrl && !alt => char::from_u32(letter)
            .and_then(Tool::from_key)
            .map(EditorKey::Tool),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_keys_match_the_windows_editor() {
        let none = Held::default();
        let ctrl = Held { ctrl: true, ..none };
        let ctrl_shift = Held {
            shift: true,
            ..ctrl
        };
        let alt = Held { alt: true, ..none };
        assert_eq!(editor_key(keysym::ESCAPE, none), Some(EditorKey::Close));
        assert_eq!(editor_key(keysym::Z, ctrl), Some(EditorKey::Undo));
        assert_eq!(editor_key(0x5a, ctrl_shift), Some(EditorKey::Redo));
        assert_eq!(editor_key(keysym::Y, ctrl), Some(EditorKey::Redo));
        assert_eq!(editor_key(keysym::C, ctrl), Some(EditorKey::Copy));
        assert_eq!(editor_key(keysym::S, ctrl), Some(EditorKey::Save));
        assert_eq!(editor_key(keysym::T, alt), Some(EditorKey::Pin));
        assert_eq!(
            editor_key(keysym::DELETE, none),
            Some(EditorKey::DeleteSelected)
        );
        assert_eq!(
            editor_key(keysym::BACKSPACE, none),
            Some(EditorKey::DeleteSelected)
        );
        assert_eq!(editor_key(keysym::DELETE, ctrl), None);
        assert_eq!(editor_key(0x72, none), Some(EditorKey::Tool(Tool::Rect)));
        assert_eq!(
            editor_key(
                0x42,
                Held {
                    shift: true,
                    ..none
                }
            ),
            Some(EditorKey::Tool(Tool::Blur)),
            "a capital chooses the same tool"
        );
        assert_eq!(
            editor_key(keysym::T, none),
            Some(EditorKey::Tool(Tool::Text))
        );
        assert_eq!(editor_key(0x72, ctrl), None, "Ctrl+R is nothing");
        assert_eq!(editor_key(0x7a, none), None, "z is no tool");
        assert_eq!(editor_key(keysym::RETURN, none), None);
    }
}
