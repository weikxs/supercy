//! The global shortcut: a key grab on the root window (`XGrabKey`), with and without Caps Lock
//! and Num Lock. A thread waits for the key presses; the main thread grabs and releases on the
//! same connection, which x11rb allows from several threads.

use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use async_channel::Sender;
use x11rb::connection::Connection;
use x11rb::protocol::Event as XEvent;
use x11rb::protocol::xproto::{Atom, ConnectionExt as _, GrabMode, ModMask, Window};
use x11rb::rust_connection::RustConnection;

use super::keys::{active_window, intern};
use super::{Event, log};
use crate::input::{HotKey, keycode_of};

/// The grabbed shortcut and its key code.
#[derive(Clone, Copy, Debug)]
struct Grabbed {
    key: HotKey,
    keycode: u8,
}

/// The shortcut that opens the history.
pub(crate) struct Shortcut {
    conn: Arc<RustConnection>,
    root: Window,
    grabbed: Arc<Mutex<Option<Grabbed>>>,
}

impl Shortcut {
    /// Connects to the X server and starts listening; nothing is grabbed yet.
    pub(crate) fn start(events: Sender<Event>) -> Result<Self, String> {
        let (conn, screen) = x11rb::connect(None).map_err(|error| error.to_string())?;
        let root = conn
            .setup()
            .roots
            .get(screen)
            .map(|screen| screen.root)
            .ok_or("the X server has no such screen")?;
        let net_active = intern(&conn, "_NET_ACTIVE_WINDOW").map_err(|error| error.to_string())?;
        let conn = Arc::new(conn);
        let grabbed = Arc::new(Mutex::new(None));
        let listener = Listener {
            conn: Arc::clone(&conn),
            root,
            net_active,
            grabbed: Arc::clone(&grabbed),
            events,
        };
        thread::Builder::new()
            .name("supercy-shortcut".into())
            .spawn(move || listener.run())
            .map_err(|error| error.to_string())?;
        Ok(Self {
            conn,
            root,
            grabbed,
        })
    }

    /// Grabs `key` in place of the current shortcut; false when another app holds it (then
    /// nothing is grabbed).
    pub(crate) fn grab(&self, key: HotKey) -> bool {
        self.release();
        let Some(keycode) = self.keycode(key.keysym) else {
            return false;
        };
        let mut done: Vec<u16> = Vec::new();
        for modifiers in key.grab_masks() {
            let granted = self
                .conn
                .grab_key(
                    false,
                    self.root,
                    ModMask::from(modifiers),
                    keycode,
                    GrabMode::ASYNC,
                    GrabMode::ASYNC,
                )
                .is_ok_and(|cookie| cookie.check().is_ok());
            if !granted {
                self.ungrab(keycode, &done);
                return false;
            }
            done.push(modifiers);
        }
        *self.grabbed.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(Grabbed { key, keycode });
        true
    }

    /// Lets the current shortcut go.
    pub(crate) fn release(&self) {
        let previous = self
            .grabbed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(previous) = previous {
            self.ungrab(previous.keycode, &previous.key.grab_masks());
        }
    }

    fn ungrab(&self, keycode: u8, masks: &[u16]) {
        for modifiers in masks {
            if let Ok(cookie) = self
                .conn
                .ungrab_key(keycode, self.root, ModMask::from(*modifiers))
            {
                let _ = cookie.check();
            }
        }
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

/// The thread that waits for the shortcut.
struct Listener {
    conn: Arc<RustConnection>,
    root: Window,
    net_active: Atom,
    grabbed: Arc<Mutex<Option<Grabbed>>>,
    events: Sender<Event>,
}

impl Listener {
    fn run(self) {
        loop {
            match self.conn.wait_for_event() {
                Ok(XEvent::KeyPress(press)) => {
                    let current = *self.grabbed.lock().unwrap_or_else(PoisonError::into_inner);
                    let pressed = current.is_some_and(|grabbed| {
                        grabbed.keycode == press.detail
                            && grabbed.key.matches_state(u16::from(press.state))
                    });
                    if pressed {
                        let previous = active_window(&*self.conn, self.root, self.net_active);
                        let _ = self.events.try_send(Event::HotKey {
                            previous,
                            time: press.time,
                        });
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    log(&format!("the shortcut listener stopped: {error}"));
                    return;
                }
            }
        }
    }
}
