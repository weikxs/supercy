//! The pairing window: this computer's name, the QR code and the code to type on the other device
//! (adding) or the field for the other device's code (joining), what happens, the check code with
//! "They match" and "They don't match", and the result. It only shows things; the app decides
//! what the buttons do.

use std::rc::Rc;

use gtk4 as gtk;
use gtk4::prelude::*;
use gtk4::{gdk, glib};

use super::{column, fill_list, row, scrolled, selection, text};
use crate::strings::Strings;
use crate::sync::pairing::{Pairing, Role, Stage};
use crate::sync::qr::Modules;

/// The window's width, in pixels.
const WIDTH: i32 = 480;
/// The QR code's side, in pixels at most.
const QR_SIDE: usize = 240;
/// Bytes per pixel of the QR texture (RGB).
const RGB: usize = 3;
/// Height of the list of windows found, in pixels.
const WINDOWS_HEIGHT: i32 = 90;

/// A click in the pairing window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PairingCommand {
    /// Open the window and show the code (adding), or join with the code typed (joining).
    Start,
    /// The check codes match.
    Match,
    /// The check codes differ.
    Differ,
    /// Switch sync on after pairing.
    TurnOn,
    /// Cancel the pairing and close the window.
    Cancel,
}

/// The window and its controls (cheap to clone: GTK objects are counted references).
#[derive(Clone)]
pub(crate) struct PairingWindow {
    window: gtk::Window,
    name: gtk::Entry,
    code: gtk::Entry,
    start: gtk::Button,
    qr: gtk::Picture,
    status: gtk::Label,
    windows: gtk::ListBox,
    windows_frame: gtk::ScrolledWindow,
    matches: gtk::Button,
    differs: gtk::Button,
    turn_on: gtk::Button,
    cancel: gtk::Button,
}

impl PairingWindow {
    /// Opens the window for `role` with `name` suggested for this computer; `on_command` hears
    /// the clicks.
    pub(crate) fn open(
        application: &gtk::Application,
        role: Role,
        name: &str,
        strings: &Strings,
        on_command: &Rc<dyn Fn(PairingCommand)>,
    ) -> Self {
        let sync = &strings.sync;
        let joining = role == Role::Join;
        let title = if joining {
            sync.join_title
        } else {
            sync.add_title
        };
        let windows = gtk::ListBox::new();
        let this = Self {
            window: gtk::Window::builder()
                .application(application)
                .title(title)
                .default_width(WIDTH)
                .build(),
            name: gtk::Entry::new(),
            code: gtk::Entry::new(),
            start: gtk::Button::with_label(if joining { sync.join } else { sync.show_code }),
            qr: gtk::Picture::new(),
            status: text(""),
            windows_frame: scrolled(&windows, WINDOWS_HEIGHT),
            windows,
            matches: gtk::Button::with_label(sync.they_match),
            differs: gtk::Button::with_label(sync.they_differ),
            turn_on: gtk::Button::with_label(sync.turn_on),
            cancel: gtk::Button::with_label(sync.cancel),
        };
        this.name.set_text(name);
        this.lay_out(strings, joining);
        this.connect(on_command);
        this.window.present();
        if joining {
            this.code.grab_focus();
        }
        this
    }

    fn lay_out(&self, strings: &Strings, joining: bool) {
        let sync = &strings.sync;
        let content = column();
        self.name.set_hexpand(true);
        content.append(&row(&[
            text(sync.name_label).upcast_ref(),
            self.name.upcast_ref(),
        ]));
        if joining {
            content.append(&text(sync.code_label));
            content.append(&self.code);
        }
        content.append(&row(&[self.start.upcast_ref()]));
        self.qr.set_can_shrink(false);
        self.qr.set_halign(gtk::Align::Center);
        self.qr.set_visible(false);
        content.append(&self.qr);
        content.append(&self.status);
        self.windows_frame.set_visible(false);
        content.append(&self.windows_frame);
        let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        content.append(&row(&[
            self.matches.upcast_ref(),
            self.differs.upcast_ref(),
            self.turn_on.upcast_ref(),
            spacer.upcast_ref(),
            self.cancel.upcast_ref(),
        ]));
        self.window.set_child(Some(&content));
    }

    fn connect(&self, on_command: &Rc<dyn Fn(PairingCommand)>) {
        let buttons = [
            (&self.start, PairingCommand::Start),
            (&self.matches, PairingCommand::Match),
            (&self.differs, PairingCommand::Differ),
            (&self.turn_on, PairingCommand::TurnOn),
            (&self.cancel, PairingCommand::Cancel),
        ];
        for (button, command) in buttons {
            let on_command = Rc::clone(on_command);
            button.connect_clicked(move |_| on_command(command));
        }
        for entry in [&self.name, &self.code] {
            let on_command = Rc::clone(on_command);
            entry.connect_activate(move |_| on_command(PairingCommand::Start));
        }
        let on_activate = Rc::clone(on_command);
        self.windows
            .connect_row_activated(move |_, _| on_activate(PairingCommand::Start));
        let on_close = Rc::clone(on_command);
        self.window.connect_close_request(move |_| {
            on_close(PairingCommand::Cancel);
            glib::Propagation::Stop
        });
    }

    /// Brings the window to the front.
    pub(crate) fn present(&self) {
        self.window.present();
    }

    /// Closes the window for good; the QR code goes with it.
    pub(crate) fn destroy(&self) {
        self.set_qr(None);
        self.window.destroy();
    }

    /// The name typed for this computer.
    pub(crate) fn name_text(&self) -> String {
        self.name.text().to_string()
    }

    /// Types `name` for this computer (the test hooks).
    pub(crate) fn set_name(&self, name: &str) {
        self.name.set_text(name);
    }

    /// The code (or QR text) typed or pasted from the other device.
    pub(crate) fn code_text(&self) -> String {
        self.code.text().to_string()
    }

    /// Types `code` as the other device's code (the test hooks).
    pub(crate) fn set_code(&self, code: &str) {
        self.code.set_text(code);
    }

    /// The row chosen in the list of windows found.
    pub(crate) fn chosen_row(&self) -> Option<usize> {
        selection(&self.windows)
    }

    /// Shows `modules` as the QR code, or removes it.
    pub(crate) fn set_qr(&self, modules: Option<&Modules>) {
        let Some(modules) = modules else {
            self.qr.set_paintable(None::<&gdk::Paintable>);
            self.qr.set_visible(false);
            return;
        };
        let (side, bytes) = modules.rgb(modules.scale_for(QR_SIDE));
        let Ok(pixels) = i32::try_from(side) else {
            return;
        };
        let texture = gdk::MemoryTexture::new(
            pixels,
            pixels,
            gdk::MemoryFormat::R8g8b8,
            &glib::Bytes::from_owned(bytes),
            side * RGB,
        );
        self.qr.set_paintable(Some(&texture));
        self.qr.set_size_request(pixels, pixels);
        self.qr.set_visible(true);
    }

    /// Shows where `pairing` stands at `now_ms`; `sync_off` offers to switch sync on after it
    /// paired.
    pub(crate) fn render(&self, pairing: &Pairing, now_ms: u64, sync_off: bool, strings: &Strings) {
        let sync = &strings.sync;
        let controls = pairing.controls();
        if !matches!(pairing.stage(), Stage::Open { .. }) {
            // The QR code holds the pairing secret: it goes as soon as the window closes.
            self.set_qr(None);
        }
        self.status.set_text(&pairing.status(now_ms, sync));
        self.name.set_sensitive(controls.can_start);
        self.code.set_sensitive(controls.can_start);
        self.start.set_sensitive(controls.can_start);
        let joining = pairing.role() == Role::Join;
        self.windows_frame.set_visible(joining && controls.choosing);
        if controls.choosing {
            let rows = pairing.window_rows(sync);
            let chosen = self.chosen_row().or(Some(0));
            fill_list(&self.windows, &rows, "", chosen);
        }
        self.matches.set_visible(controls.can_answer);
        self.differs.set_visible(controls.can_answer);
        let paired = matches!(pairing.stage(), Stage::Paired(_));
        self.turn_on
            .set_visible(paired && sync_off && !controls.can_answer);
        self.cancel.set_label(if controls.can_cancel {
            sync.cancel
        } else {
            strings.close
        });
    }

    /// Updates only the status text (the countdown).
    pub(crate) fn tick(&self, pairing: &Pairing, now_ms: u64, strings: &Strings) {
        self.status.set_text(&pairing.status(now_ms, &strings.sync));
    }
}
