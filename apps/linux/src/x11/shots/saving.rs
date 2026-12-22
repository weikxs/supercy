//! Saving a PNG: the file window (the desktop's own, through the portal when there is one) with
//! the screenshot name of now, then the file is written; a failure is told in a message window.

use std::cell::RefCell;
use std::rc::Rc;

use gtk4 as gtk;
use gtk4::prelude::*;
use gtk4::{gio, glib};

use crate::saving::{LocalTime, screenshot_name};
use crate::strings::Strings;
use crate::x11::dialogs;

/// Asks where to save `png` and writes it there; `saved` runs once it is written.
pub(crate) fn save_png(
    application: &gtk::Application,
    parent: Option<&gtk::Window>,
    png: Vec<u8>,
    strings: &'static Strings,
    saved: impl FnOnce() + 'static,
) {
    let shots = &strings.shots;
    let chooser = gtk::FileChooserNative::new(
        Some(shots.save_as),
        parent,
        gtk::FileChooserAction::Save,
        None,
        None,
    );
    chooser.set_modal(true);
    chooser.set_current_name(&screenshot_name(local_time()));
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(shots.png_image));
    filter.add_pattern("*.png");
    chooser.add_filter(&filter);
    // The window lives until it answers: it keeps itself here, and lets go in its answer.
    let keep: Rc<RefCell<Option<gtk::FileChooserNative>>> = Rc::default();
    let application = application.clone();
    let saved = RefCell::new(Some(saved));
    let kept = Rc::clone(&keep);
    chooser.connect_response(move |chooser, response| {
        kept.borrow_mut().take();
        if response != gtk::ResponseType::Accept {
            return;
        }
        let Some(path) = chooser.file().and_then(|file: gio::File| file.path()) else {
            return;
        };
        match std::fs::write(&path, &png) {
            Ok(()) => {
                if let Some(saved) = saved.borrow_mut().take() {
                    saved();
                }
            }
            Err(error) => dialogs::show(
                &application,
                strings.app_name,
                &format!("{}\n\n{error}", shots.save_failed),
                &[strings.ok],
                |_| {},
            ),
        }
    });
    *keep.borrow_mut() = Some(chooser.clone());
    chooser.show();
}

/// The time now on this computer's clock.
fn local_time() -> LocalTime {
    let now = glib::DateTime::now_local().ok();
    let part = |read: fn(&glib::DateTime) -> i32| now.as_ref().map_or(0, read);
    LocalTime {
        year: part(glib::DateTime::year),
        month: part(glib::DateTime::month),
        day: part(glib::DateTime::day_of_month),
        hour: part(glib::DateTime::hour),
        minute: part(glib::DateTime::minute),
        second: part(glib::DateTime::second),
    }
}
