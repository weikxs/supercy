//! Saving a PNG: the file window (the desktop's own, through the portal when there is one) with
//! the screenshot name of now, then the file is written through GIO, so a place that is not a
//! local path (a network share, say) works too; a failure is told in a message window.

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
        let Some(file) = chooser.file() else {
            show_failure(&application, strings, None);
            return;
        };
        let application = application.clone();
        let saved = saved.borrow_mut().take();
        write_png(&file, png.clone(), move |outcome| match outcome {
            Ok(()) => {
                if let Some(saved) = saved {
                    saved();
                }
            }
            Err(error) => show_failure(&application, strings, Some(&error)),
        });
    });
    *keep.borrow_mut() = Some(chooser.clone());
    chooser.show();
}

/// Writes `png` to `file`, replacing what is there, without blocking the main loop; `done` gets
/// the outcome.
fn write_png(file: &gio::File, png: Vec<u8>, done: impl FnOnce(Result<(), glib::Error>) + 'static) {
    file.replace_contents_async(
        png,
        None,
        false,
        gio::FileCreateFlags::REPLACE_DESTINATION,
        None::<&gio::Cancellable>,
        move |outcome| done(outcome.map(drop).map_err(|(_, error)| error)),
    );
}

/// Tells that saving failed, with the reason when there is one.
fn show_failure(
    application: &gtk::Application,
    strings: &'static Strings,
    error: Option<&glib::Error>,
) {
    let message = match error {
        Some(error) => format!("{}\n\n{error}", strings.shots.save_failed),
        None => strings.shots.save_failed.to_owned(),
    };
    dialogs::show(
        application,
        strings.app_name,
        &message,
        &[strings.ok],
        |_| {},
    );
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `write_png` on a main loop of its own until it is done.
    fn write_and_wait(file: &gio::File, png: Vec<u8>) -> Result<(), glib::Error> {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let outcome = Rc::new(RefCell::new(None));
                let kept = Rc::clone(&outcome);
                write_png(file, png, move |result| *kept.borrow_mut() = Some(result));
                while outcome.borrow().is_none() {
                    context.iteration(true);
                }
                outcome.take().expect("written")
            })
            .expect("own main context")
    }

    #[test]
    fn a_png_is_written_through_gio_and_replaces_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shot.png");
        std::fs::write(&path, b"older and longer").unwrap();
        let file = gio::File::for_path(&path);
        write_and_wait(&file, vec![0x89, b'P', b'N', b'G']).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), [0x89, b'P', b'N', b'G']);
    }

    #[test]
    fn a_place_that_cannot_be_written_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let file = gio::File::for_path(dir.path().join("missing").join("shot.png"));
        assert!(write_and_wait(&file, vec![1, 2, 3]).is_err());
    }
}
