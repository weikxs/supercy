//! The X server as screenshots and pins need it: the root window's pixels (`GetImage`, which
//! holds every monitor), and the window manager hints GTK 4 no longer offers — above the other
//! windows, out of the taskbar and pager — plus placing and sizing a window. GTK's windows are
//! reached by their X11 ids.

use gtk4 as gtk;
use gtk4::prelude::*;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, EventMask,
    ImageFormat, ImageOrder, PropMode, Window,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use super::keys::intern;
use super::log;
use crate::screenshot::Frozen;

/// `_NET_WM_STATE` actions.
const STATE_ADD: u32 = 1;
/// `_NET_WM_STATE` source: a normal application.
const SOURCE_APPLICATION: u32 = 1;

type Fallible<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Atoms of the window manager hints.
struct Atoms {
    wm_state: Atom,
    above: Atom,
    skip_taskbar: Atom,
    skip_pager: Atom,
    supporting_wm: Atom,
}

/// A connection for screenshots and pins, used on the main thread.
pub(crate) struct Screen {
    conn: RustConnection,
    root: Window,
    root_depth: u8,
    atoms: Atoms,
}

impl Screen {
    /// Connects to the X server.
    pub(crate) fn connect() -> Result<Self, String> {
        Self::open().map_err(|error| error.to_string())
    }

    fn open() -> Fallible<Self> {
        let (conn, screen) = x11rb::connect(None)?;
        let (root, root_depth) = conn
            .setup()
            .roots
            .get(screen)
            .map(|screen| (screen.root, screen.root_depth))
            .ok_or("the X server has no such screen")?;
        let atoms = Atoms {
            wm_state: intern(&conn, "_NET_WM_STATE")?,
            above: intern(&conn, "_NET_WM_STATE_ABOVE")?,
            skip_taskbar: intern(&conn, "_NET_WM_STATE_SKIP_TASKBAR")?,
            skip_pager: intern(&conn, "_NET_WM_STATE_SKIP_PAGER")?,
            supporting_wm: intern(&conn, "_NET_SUPPORTING_WM_CHECK")?,
        };
        Ok(Self {
            conn,
            root,
            root_depth,
            atoms,
        })
    }

    /// Everything on every monitor, as it is now; `None` when the server refused or the screen
    /// has an unusual pixel format (logged).
    pub(crate) fn grab(&self) -> Option<Frozen> {
        match self.try_grab() {
            Ok(Some(frozen)) => Some(frozen),
            Ok(None) => {
                log("the screen's pixel format is not supported for screenshots");
                None
            }
            Err(error) => {
                log(&format!("the screen could not be captured: {error}"));
                None
            }
        }
    }

    fn try_grab(&self) -> Fallible<Option<Frozen>> {
        // The root's size now: RandR changes it when monitors come and go.
        let geometry = self.conn.get_geometry(self.root)?.reply()?;
        let image = self
            .conn
            .get_image(
                ImageFormat::Z_PIXMAP,
                self.root,
                0,
                0,
                geometry.width,
                geometry.height,
                u32::MAX,
            )?
            .reply()?;
        let setup = self.conn.setup();
        let depth = if image.depth == 0 {
            self.root_depth
        } else {
            image.depth
        };
        let bits_per_pixel = setup
            .pixmap_formats
            .iter()
            .find(|format| format.depth == depth)
            .map_or(0, |format| format.bits_per_pixel);
        let msb_first = setup.image_byte_order == ImageOrder::MSB_FIRST;
        Ok(Frozen::from_x11(
            image.data,
            geometry.width,
            geometry.height,
            bits_per_pixel,
            msb_first,
        ))
    }

    /// Keeps `window` above the others and out of the taskbar and the pager: asks the window
    /// manager, or sets the state itself in a session without one.
    pub(crate) fn keep_above(&self, window: Window) {
        let Atoms {
            wm_state,
            above,
            skip_taskbar,
            skip_pager,
            ..
        } = self.atoms;
        let result = if self.has_window_manager() {
            [(above, skip_taskbar), (skip_pager, 0)]
                .into_iter()
                .try_for_each(|(first, second)| self.ask_state(window, first, second))
        } else {
            self.conn
                .change_property32(
                    PropMode::REPLACE,
                    window,
                    wm_state,
                    AtomEnum::ATOM,
                    &[above, skip_taskbar, skip_pager],
                )
                .map(drop)
                .map_err(Into::into)
        };
        self.finish(result, "the pin could not be kept above other windows");
    }

    fn ask_state(&self, window: Window, first: Atom, second: Atom) -> Fallible<()> {
        let message = ClientMessageEvent::new(
            32,
            window,
            self.atoms.wm_state,
            [STATE_ADD, first, second, SOURCE_APPLICATION, 0],
        );
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        self.conn.send_event(false, self.root, mask, message)?;
        Ok(())
    }

    fn has_window_manager(&self) -> bool {
        self.conn
            .get_property(
                false,
                self.root,
                self.atoms.supporting_wm,
                AtomEnum::WINDOW,
                0,
                1,
            )
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .is_some_and(|reply| reply.value_len > 0)
    }

    /// Moves `window` to (`x`, `y`) of the root window, and sizes it when `size` is given
    /// (physical pixels).
    pub(crate) fn place(&self, window: Window, x: i32, y: i32, size: Option<(i32, i32)>) {
        let mut aux = ConfigureWindowAux::new().x(x).y(y);
        if let Some((width, height)) = size {
            let positive = |value: i32| u32::try_from(value.max(1)).unwrap_or(1);
            aux = aux.width(positive(width)).height(positive(height));
        }
        let result = self
            .conn
            .configure_window(window, &aux)
            .map(drop)
            .map_err(Into::into);
        self.finish(result, "a window could not be moved");
    }

    /// Where `window`'s left-top corner is on the root window.
    pub(crate) fn origin(&self, window: Window) -> Option<(i32, i32)> {
        let reply = self
            .conn
            .translate_coordinates(window, self.root, 0, 0)
            .ok()?
            .reply()
            .ok()?;
        Some((i32::from(reply.dst_x), i32::from(reply.dst_y)))
    }

    /// The pointer relative to `window`'s left-top corner (physical pixels).
    pub(crate) fn pointer_in(&self, window: Window) -> Option<(i32, i32)> {
        let reply = self.conn.query_pointer(window).ok()?.reply().ok()?;
        Some((i32::from(reply.win_x), i32::from(reply.win_y)))
    }

    fn finish(&self, result: Fallible<()>, what: &str) {
        let flushed = result.and_then(|()| self.conn.flush().map_err(Into::into));
        if let Err(error) = flushed {
            log(&format!("{what}: {error}"));
        }
    }
}

/// The X11 id of a GTK window once it is realized; `None` before that or off X11.
pub(crate) fn xid(window: &gtk::Window) -> Option<Window> {
    let surface = window.surface()?;
    let surface = surface.downcast_ref::<gdk4_x11::X11Surface>()?;
    Window::try_from(surface.xid()).ok()
}
