//! Screenshots and images from the history: the screen is frozen, the area chosen on it, and the
//! result copied, pinned, saved or annotated, then kept in the history as a screenshot (as on
//! Windows, even while recording is paused); Alt+T and Ctrl+E pin or annotate a history image.

use std::rc::Rc;
use std::time::Duration;

use cy_ffi::{ImageOrigin, SavedAnnotation};
use gtk4::glib;

use super::{App, with};
use crate::image;
use crate::screenshot::{Frozen, Intent};
use crate::x11::editor;
use crate::x11::screen::Screen;
use crate::x11::shots::overlay::{self, Selected};
use crate::x11::shots::{copy_png, pins, saving};
use crate::x11::{dialogs, hooks, log};

/// Time for the history window or the tray's menu to leave the screen before it is captured.
const CAPTURE_DELAY: Duration = Duration::from_millis(200);

impl App {
    /// Freezes the screen and lets the user choose an area; `from_tray` waits for the menu to
    /// close first.
    pub(super) fn capture(self: &Rc<Self>, from_tray: bool) {
        if self.capturing.replace(true) {
            return;
        }
        let history_shown = self.popup.is_visible();
        if history_shown {
            self.close_history();
        }
        let delay = if from_tray || history_shown {
            CAPTURE_DELAY
        } else {
            Duration::ZERO
        };
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(delay, move || with(&weak, App::choose_area));
    }

    fn choose_area(self: &Rc<Self>) {
        let Some(frozen) = self.desk.screen.as_ref().and_then(Screen::grab) else {
            self.capturing.set(false);
            self.tell(self.strings.get().shots.grab_failed);
            return;
        };
        let frozen = Rc::new(frozen);
        let kept = Rc::clone(&frozen);
        let weak = Rc::downgrade(self);
        let shown = overlay::select(&self.application, frozen, move |selected| {
            with(&weak, |app| {
                app.capturing.set(false);
                match selected {
                    Some(selected) => app.finish_capture(&kept, selected),
                    None => hooks::note("capture cancelled"),
                }
            });
        });
        if !shown {
            self.capturing.set(false);
            self.tell(self.strings.get().shots.grab_failed);
        }
    }

    /// Copies, pins, saves or annotates the chosen area, and keeps it in the history.
    fn finish_capture(&self, frozen: &Frozen, selected: Selected) {
        let Some(pixels) = frozen.crop(selected.area) else {
            return;
        };
        let Some(png) = image::encode_png(&pixels) else {
            log("the screenshot could not be encoded");
            return;
        };
        hooks::note(&format!(
            "captured {} {}x{}",
            selected.intent.name(),
            pixels.width,
            pixels.height
        ));
        let strings = self.strings.get();
        match selected.intent {
            Intent::Copy => {
                if !copy_png(png.clone(), pixels.width, pixels.height) {
                    log("the screenshot could not be put on the clipboard");
                }
            }
            Intent::Pin => {
                let at = (selected.area.x, selected.area.y);
                pins::open(&self.desk, strings, &pixels, png.clone(), Some(at));
            }
            Intent::Save => {
                saving::save_png(&self.application, None, png.clone(), strings, || {});
            }
            Intent::Edit => {
                if !editor::open(&self.desk, strings, png.clone()) {
                    self.tell(strings.shots.editor_open_failed);
                }
            }
        }
        self.desk
            .record(png, &pixels, ImageOrigin::Screenshot, None);
    }

    /// Pins a history image to the screen.
    pub(super) fn pin_image(&self, png: &[u8]) {
        match image::decode_png(png) {
            Some(pixels) => {
                pins::open(&self.desk, self.strings.get(), &pixels, png.to_vec(), None);
            }
            None => log("the image could not be read"),
        }
    }

    /// Opens a history image in the editor.
    pub(super) fn edit_image(&self, png: Vec<u8>) {
        let strings = self.strings.get();
        if !editor::open(&self.desk, strings, png) {
            self.tell(strings.shots.editor_open_failed);
        }
    }

    /// Opens an image made in the editor with its shapes.
    pub(super) fn edit_saved(&self, saved: SavedAnnotation) {
        let strings = self.strings.get();
        if !editor::open_saved(&self.desk, strings, saved) {
            self.tell(strings.shots.editor_open_failed);
        }
    }

    /// Says `message` in a small window (and in the log).
    fn tell(&self, message: &str) {
        log(message);
        let strings = self.strings.get();
        dialogs::show(
            &self.application,
            strings.app_name,
            message,
            &[strings.ok],
            |_| {},
        );
    }
}
