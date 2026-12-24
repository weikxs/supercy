//! Pasting into the window in front: it gets the focus back, then the paste keys are pressed
//! with `XTest`, as if typed. Also the small X helpers the other threads share.

use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, InputFocus, KEY_PRESS_EVENT,
    KEY_RELEASE_EVENT, Window,
};
use x11rb::protocol::xtest::{self, ConnectionExt as _};
use x11rb::rust_connection::RustConnection;

use crate::input::{Stroke, keycode_of, type_keys};

/// `_NET_ACTIVE_WINDOW` source: a pager or taskbar, which window managers obey without
/// focus-stealing checks.
const SOURCE_PAGER: u32 = 2;

/// The atom named `name`.
pub(crate) fn intern(
    conn: &impl Connection,
    name: &str,
) -> Result<Atom, Box<dyn std::error::Error + Send + Sync>> {
    Ok(conn.intern_atom(false, name.as_bytes())?.reply()?.atom)
}

/// The window in front: the window manager's active window, else the one with the focus.
pub(crate) fn active_window(
    conn: &impl Connection,
    root: Window,
    net_active: Atom,
) -> Option<Window> {
    let active = conn
        .get_property(false, root, net_active, AtomEnum::WINDOW, 0, 1)
        .ok()
        .and_then(|cookie| cookie.reply().ok())
        .and_then(|reply| reply.value32().and_then(|mut values| values.next()))
        .filter(|window| *window != x11rb::NONE);
    active.or_else(|| {
        conn.get_input_focus()
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .map(|reply| reply.focus)
            // 0 is no focus, 1 is "pointer root".
            .filter(|window| *window > 1)
    })
}

/// A connection for focusing windows and pressing keys.
pub(crate) struct Keys {
    conn: RustConnection,
    root: Window,
    net_active: Atom,
}

impl Keys {
    /// Connects to the X server; fails without the `XTest` extension.
    pub(crate) fn connect() -> Result<Self, String> {
        let (conn, screen) = x11rb::connect(None).map_err(|error| error.to_string())?;
        let root = conn
            .setup()
            .roots
            .get(screen)
            .map(|screen| screen.root)
            .ok_or("the X server has no such screen")?;
        let has_xtest = conn
            .extension_information(xtest::X11_EXTENSION_NAME)
            .map_err(|error| error.to_string())?
            .is_some();
        if !has_xtest {
            return Err("the X server has no XTEST extension".to_owned());
        }
        let net_active = intern(&conn, "_NET_ACTIVE_WINDOW").map_err(|error| error.to_string())?;
        Ok(Self {
            conn,
            root,
            net_active,
        })
    }

    /// Gives `window` the focus again: asks the window manager, and sets the focus directly for
    /// a session without one.
    pub(crate) fn activate(&self, window: Window) {
        let message = ClientMessageEvent::new(
            32,
            window,
            self.net_active,
            [SOURCE_PAGER, x11rb::CURRENT_TIME, 0, 0, 0],
        );
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        if let Ok(cookie) = self.conn.send_event(false, self.root, mask, message) {
            let _ = cookie.check();
        }
        if let Ok(cookie) =
            self.conn
                .set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME)
        {
            // Fails harmlessly when the window manager has its own idea (or it is not viewable).
            let _ = cookie.check();
        }
    }

    /// Holds `modifiers`, presses and releases `key`, then lets the modifiers go (all key
    /// symbols); false when a key is not on the keyboard map or the server refused. Every key
    /// is released even after a refusal, so no modifier stays held.
    pub(crate) fn press(&self, modifiers: &[u32], key: u32) -> bool {
        let codes: Option<Vec<u8>> = modifiers
            .iter()
            .chain([&key])
            .map(|keysym| self.keycode(*keysym))
            .collect();
        let Some(codes) = codes else {
            return false;
        };
        type_keys(&codes, |stroke| {
            let (kind, code) = match stroke {
                Stroke::Down(code) => (KEY_PRESS_EVENT, code),
                Stroke::Up(code) => (KEY_RELEASE_EVENT, code),
            };
            self.conn
                .xtest_fake_input(kind, code, x11rb::CURRENT_TIME, self.root, 0, 0, 0)
                .is_ok_and(|cookie| cookie.check().is_ok())
        })
    }

    fn keycode(&self, keysym: u32) -> Option<u8> {
        let setup = self.conn.setup();
        let first = setup.min_keycode;
        let count = setup.max_keycode.saturating_sub(first).saturating_add(1);
        let reply = self
            .conn
            .get_keyboard_mapping(first, count)
            .ok()?
            .reply()
            .ok()?;
        keycode_of(keysym, first, reply.keysyms_per_keycode, &reply.keysyms)
    }
}
