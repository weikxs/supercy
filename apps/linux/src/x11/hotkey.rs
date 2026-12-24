//! The global shortcuts, one to open the history and one to take a screenshot: key grabs on the
//! root window (`XGrabKey`), with and without Caps Lock and Num Lock. A thread waits for the key
//! presses; the main thread grabs and releases on the same connection, which x11rb allows from
//! several threads. The two never share a key, and both are grabbed again when the keyboard
//! layout changes (the key codes may move).

use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use async_channel::Sender;
use x11rb::connection::Connection;
use x11rb::protocol::Event as XEvent;
use x11rb::protocol::xproto::{Atom, ConnectionExt as _, GrabMode, Mapping, ModMask, Window};
use x11rb::rust_connection::RustConnection;

use super::keys::{active_window, intern};
use super::{Event, log};
use crate::input::{HotKey, keycode_of};

/// What a shortcut does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Purpose {
    /// Opens the history.
    History,
    /// Takes a screenshot.
    Capture,
}

impl Purpose {
    fn index(self) -> usize {
        match self {
            Self::History => 0,
            Self::Capture => 1,
        }
    }
}

/// A grabbed shortcut and its key code.
#[derive(Clone, Copy, Debug)]
struct Grabbed {
    key: HotKey,
    keycode: u8,
}

/// The grabbed shortcuts, by [`Purpose::index`].
type Grabs = [Option<Grabbed>; 2];

/// Whether the shortcut other than `purpose`'s already holds `keycode` with `modifiers`: one
/// client's second grab of a key succeeds silently, and the key would then do only one thing.
fn is_held_by_other(grabs: &Grabs, purpose: Purpose, keycode: u8, modifiers: u16) -> bool {
    grabs.iter().enumerate().any(|(index, grabbed)| {
        index != purpose.index()
            && grabbed.is_some_and(|grabbed| {
                grabbed.keycode == keycode && grabbed.key.modifiers == modifiers
            })
    })
}

fn lock(grabbed: &Mutex<Grabs>) -> std::sync::MutexGuard<'_, Grabs> {
    grabbed.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The shortcuts that open the history and take screenshots.
pub(crate) struct Shortcut {
    conn: Arc<RustConnection>,
    root: Window,
    grabbed: Arc<Mutex<Grabs>>,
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
        let grabbed = Arc::new(Mutex::new([None; 2]));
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

    /// Grabs `key` in place of the shortcut for `purpose`; false when another app holds it or
    /// it is the other shortcut's key (then nothing is grabbed for it).
    pub(crate) fn grab(&self, purpose: Purpose, key: HotKey) -> bool {
        let mut grabs = lock(&self.grabbed);
        if let Some(previous) = grabs[purpose.index()].take() {
            ungrab(
                &self.conn,
                self.root,
                previous.keycode,
                &previous.key.grab_masks(),
            );
        }
        let Some(keycode) = keycode(&self.conn, key.keysym) else {
            return false;
        };
        if is_held_by_other(&grabs, purpose, keycode, key.modifiers) {
            log(&format!("{} is the other shortcut already", key.label()));
            return false;
        }
        let granted = grab_key(&self.conn, self.root, key, keycode);
        if granted {
            grabs[purpose.index()] = Some(Grabbed { key, keycode });
        }
        granted
    }

    /// Lets every shortcut go.
    pub(crate) fn release_all(&self) {
        self.release(Purpose::History);
        self.release(Purpose::Capture);
    }

    /// Lets the shortcut for `purpose` go.
    pub(crate) fn release(&self, purpose: Purpose) {
        let previous = lock(&self.grabbed)[purpose.index()].take();
        if let Some(previous) = previous {
            ungrab(
                &self.conn,
                self.root,
                previous.keycode,
                &previous.key.grab_masks(),
            );
        }
    }
}

/// Grabs `key` (on `keycode`) with every lock mask; false, with nothing left grabbed, when
/// another app holds one of them.
fn grab_key(conn: &RustConnection, root: Window, key: HotKey, keycode: u8) -> bool {
    let mut done: Vec<u16> = Vec::new();
    for modifiers in key.grab_masks() {
        let granted = conn
            .grab_key(
                false,
                root,
                ModMask::from(modifiers),
                keycode,
                GrabMode::ASYNC,
                GrabMode::ASYNC,
            )
            .is_ok_and(|cookie| cookie.check().is_ok());
        if !granted {
            ungrab(conn, root, keycode, &done);
            return false;
        }
        done.push(modifiers);
    }
    true
}

fn ungrab(conn: &RustConnection, root: Window, keycode: u8, masks: &[u16]) {
    for modifiers in masks {
        if let Ok(cookie) = conn.ungrab_key(keycode, root, ModMask::from(*modifiers)) {
            let _ = cookie.check();
        }
    }
}

/// The key code that types `keysym` in the keyboard layout now.
fn keycode(conn: &RustConnection, keysym: u32) -> Option<u8> {
    let setup = conn.setup();
    let first = setup.min_keycode;
    let count = setup.max_keycode.saturating_sub(first).saturating_add(1);
    let reply = conn.get_keyboard_mapping(first, count).ok()?.reply().ok()?;
    keycode_of(keysym, first, reply.keysyms_per_keycode, &reply.keysyms)
}

/// The thread that waits for the shortcut.
struct Listener {
    conn: Arc<RustConnection>,
    root: Window,
    net_active: Atom,
    grabbed: Arc<Mutex<Grabs>>,
    events: Sender<Event>,
}

impl Listener {
    fn run(self) {
        loop {
            match self.conn.wait_for_event() {
                Ok(XEvent::MappingNotify(notify)) if notify.request == Mapping::KEYBOARD => {
                    self.regrab();
                }
                Ok(XEvent::KeyPress(press)) => {
                    let grabs = *lock(&self.grabbed);
                    let pressed = |purpose: Purpose| {
                        grabs[purpose.index()].is_some_and(|grabbed| {
                            grabbed.keycode == press.detail
                                && grabbed.key.matches_state(u16::from(press.state))
                        })
                    };
                    if pressed(Purpose::History) {
                        let previous = active_window(&*self.conn, self.root, self.net_active);
                        let _ = self.events.try_send(Event::HotKey {
                            previous,
                            time: press.time,
                        });
                    } else if pressed(Purpose::Capture) {
                        let _ = self.events.try_send(Event::CaptureKey);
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

    /// The keyboard layout changed: each shortcut is grabbed again on the key code that now
    /// types it.
    fn regrab(&self) {
        let mut grabs = lock(&self.grabbed);
        for purpose in [Purpose::History, Purpose::Capture] {
            let Some(old) = grabs[purpose.index()].take() else {
                continue;
            };
            ungrab(&self.conn, self.root, old.keycode, &old.key.grab_masks());
            let regrabbed = keycode(&self.conn, old.key.keysym)
                .filter(|code| !is_held_by_other(&grabs, purpose, *code, old.key.modifiers))
                .filter(|code| grab_key(&self.conn, self.root, old.key, *code));
            match regrabbed {
                Some(keycode) => {
                    grabs[purpose.index()] = Some(Grabbed {
                        key: old.key,
                        keycode,
                    });
                }
                None => log(&format!(
                    "{} could not be grabbed again after a keyboard change",
                    old.key.label()
                )),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{keysym, mask};

    #[test]
    fn a_key_held_by_the_other_shortcut_is_not_grabbed_twice() {
        let history = HotKey {
            modifiers: mask::SHIFT | mask::SUPER,
            keysym: keysym::V,
        };
        let grabs: Grabs = [
            Some(Grabbed {
                key: history,
                keycode: 55,
            }),
            None,
        ];
        assert!(is_held_by_other(
            &grabs,
            Purpose::Capture,
            55,
            history.modifiers
        ));
        assert!(
            !is_held_by_other(&grabs, Purpose::History, 55, history.modifiers),
            "its own key may be grabbed again"
        );
        assert!(!is_held_by_other(
            &grabs,
            Purpose::Capture,
            55,
            mask::CONTROL
        ));
        assert!(!is_held_by_other(
            &grabs,
            Purpose::Capture,
            38,
            history.modifiers
        ));
    }
}
