//! The devices window: the group's devices with what can be done with each, this computer's
//! name, the items other devices deleted here, the two sync settings and leaving sync. It only
//! shows things; the app decides what the buttons do.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use cy_ffi::{HiddenItem, Settings, SyncDevice};
use gtk4 as gtk;
use gtk4::glib;
use gtk4::prelude::*;

use super::{column, fill_list, row, scrolled, selection, text};
use crate::strings::Strings;
use crate::sync::devices::{actions, hidden_row, row as device_row};

/// The window's width, in pixels.
const WIDTH: i32 = 640;
/// Heights of the two lists, in pixels.
const DEVICES_HEIGHT: i32 = 160;
const DELETED_HEIGHT: i32 = 110;

/// A click in the devices window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DevicesCommand {
    /// Confirm the selected device.
    Confirm,
    /// Resume sync with the selected device.
    Resume,
    /// Remove the selected device (after asking).
    Remove,
    /// Save the name typed for this computer.
    Rename,
    /// Restore the selected deleted item.
    Restore,
    /// One of the two settings changed.
    Settings,
    /// Leave sync (after asking).
    Leave,
    /// Close the window.
    Close,
}

/// What the window lists, shared with its signal handlers.
#[derive(Default)]
struct Shown {
    devices: RefCell<Vec<SyncDevice>>,
    hidden: RefCell<Vec<HiddenItem>>,
    /// The window is being filled: the check boxes' changes are not the person's.
    filling: Cell<bool>,
}

/// The window and its controls (cheap to clone: GTK objects are counted references).
#[derive(Clone)]
pub(crate) struct DevicesWindow {
    window: gtk::Window,
    status: gtk::Label,
    list: gtk::ListBox,
    confirm: gtk::Button,
    resume: gtk::Button,
    remove: gtk::Button,
    name: gtk::Entry,
    rename: gtk::Button,
    deleted: gtk::ListBox,
    restore: gtk::Button,
    write_back: gtk::CheckButton,
    clear: gtk::CheckButton,
    leave: gtk::Button,
    shown: Rc<Shown>,
}

impl DevicesWindow {
    /// Opens the window (empty until [`DevicesWindow::show`]); `on_command` hears the clicks.
    pub(crate) fn open(
        application: &gtk::Application,
        strings: &Strings,
        on_command: &Rc<dyn Fn(DevicesCommand)>,
    ) -> Self {
        let sync = &strings.sync;
        let window = gtk::Window::builder()
            .application(application)
            .title(sync.devices_title)
            .default_width(WIDTH)
            .build();
        let this = Self {
            window,
            status: text(""),
            list: gtk::ListBox::new(),
            confirm: gtk::Button::with_label(sync.confirm),
            resume: gtk::Button::with_label(sync.resume),
            remove: gtk::Button::with_label(sync.remove),
            name: gtk::Entry::new(),
            rename: gtk::Button::with_label(sync.rename),
            deleted: gtk::ListBox::new(),
            restore: gtk::Button::with_label(sync.restore),
            write_back: gtk::CheckButton::with_label(sync.write_back),
            clear: gtk::CheckButton::with_label(sync.clear_everywhere),
            leave: gtk::Button::with_label(sync.leave),
            shown: Rc::default(),
        };
        let close = gtk::Button::with_label(strings.close);
        this.lay_out(strings, &close);
        this.connect(&close, on_command);
        this.window.present();
        this
    }

    fn lay_out(&self, strings: &Strings, close: &gtk::Button) {
        let sync = &strings.sync;
        let content = column();
        content.append(&self.status);
        content.append(&scrolled(&self.list, DEVICES_HEIGHT));
        content.append(&row(&[
            self.confirm.upcast_ref(),
            self.resume.upcast_ref(),
            self.remove.upcast_ref(),
        ]));
        self.name.set_hexpand(true);
        content.append(&row(&[
            text(sync.name_label).upcast_ref(),
            self.name.upcast_ref(),
            self.rename.upcast_ref(),
        ]));
        content.append(&text(sync.recently_deleted));
        content.append(&scrolled(&self.deleted, DELETED_HEIGHT));
        content.append(&row(&[self.restore.upcast_ref()]));
        content.append(&self.write_back);
        let risk = text(sync.write_back_risk);
        risk.add_css_class("dim-label");
        content.append(&risk);
        content.append(&self.clear);
        let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        content.append(&row(&[
            self.leave.upcast_ref(),
            spacer.upcast_ref(),
            close.upcast_ref(),
        ]));
        self.window.set_child(Some(&content));
    }

    fn connect(&self, close: &gtk::Button, on_command: &Rc<dyn Fn(DevicesCommand)>) {
        let buttons = [
            (&self.confirm, DevicesCommand::Confirm),
            (&self.resume, DevicesCommand::Resume),
            (&self.remove, DevicesCommand::Remove),
            (&self.rename, DevicesCommand::Rename),
            (&self.restore, DevicesCommand::Restore),
            (&self.leave, DevicesCommand::Leave),
            (close, DevicesCommand::Close),
        ];
        for (button, command) in buttons {
            let on_command = Rc::clone(on_command);
            button.connect_clicked(move |_| on_command(command));
        }
        let on_command_name = Rc::clone(on_command);
        self.name
            .connect_activate(move |_| on_command_name(DevicesCommand::Rename));
        for check in [&self.write_back, &self.clear] {
            let on_command = Rc::clone(on_command);
            let shown = Rc::clone(&self.shown);
            check.connect_toggled(move |_| {
                if !shown.filling.get() {
                    on_command(DevicesCommand::Settings);
                }
            });
        }
        for list in [&self.list, &self.deleted] {
            let this = self.clone();
            list.connect_row_selected(move |_, _| this.update_actions());
        }
        let on_close = Rc::clone(on_command);
        self.window.connect_close_request(move |_| {
            on_close(DevicesCommand::Close);
            glib::Propagation::Stop
        });
    }

    /// Brings the window to the front.
    pub(crate) fn present(&self) {
        self.window.present();
    }

    /// The window, to own the questions asked about it.
    pub(crate) fn window(&self) -> &gtk::Window {
        &self.window
    }

    /// Closes the window for good.
    pub(crate) fn destroy(&self) {
        self.window.destroy();
    }

    /// Shows `devices`, the `hidden` items and the settings; `status` is sync's state in a line,
    /// `name` this computer's name when the field is to be filled.
    #[allow(
        clippy::too_many_arguments,
        reason = "everything the window shows at once"
    )]
    pub(crate) fn show(
        &self,
        status: &str,
        devices: Vec<SyncDevice>,
        hidden: Vec<HiddenItem>,
        settings: Option<&Settings>,
        name: Option<&str>,
        now_ms: u64,
        strings: &Strings,
    ) {
        let sync = &strings.sync;
        self.shown.filling.set(true);
        self.status.set_text(status);
        let selected_id = self.selected_device().map(|device| device.device_id);
        let rows: Vec<String> = devices
            .iter()
            .map(|device| device_row(device, now_ms, sync))
            .collect();
        let selected =
            selected_id.and_then(|id| devices.iter().position(|device| device.device_id == id));
        let set_up = !devices.is_empty();
        *self.shown.devices.borrow_mut() = devices;
        fill_list(&self.list, &rows, sync.not_set_up_hint, selected);
        let hidden_rows: Vec<String> = hidden
            .iter()
            .map(|item| hidden_row(item, now_ms, sync, strings.image))
            .collect();
        *self.shown.hidden.borrow_mut() = hidden;
        fill_list(&self.deleted, &hidden_rows, sync.nothing_deleted, None);
        if let Some(name) = name {
            self.name.set_text(name);
        }
        for widget in [
            self.name.upcast_ref::<gtk::Widget>(),
            self.rename.upcast_ref(),
            self.leave.upcast_ref(),
        ] {
            widget.set_sensitive(set_up);
        }
        if let Some(settings) = settings {
            self.write_back.set_active(settings.sync_write_to_clipboard);
            self.clear.set_active(settings.sync_clear);
        }
        self.update_actions();
        self.shown.filling.set(false);
    }

    /// Offers what can be done with the selected device and the selected deleted item.
    pub(crate) fn update_actions(&self) {
        let offered = actions(self.selected_device().as_ref());
        self.confirm.set_sensitive(offered.confirm);
        self.resume.set_sensitive(offered.resume);
        self.remove.set_sensitive(offered.remove);
        self.restore.set_sensitive(self.selected_hidden().is_some());
    }

    /// The selected device.
    pub(crate) fn selected_device(&self) -> Option<SyncDevice> {
        let index = selection(&self.list)?;
        self.shown.devices.borrow().get(index).cloned()
    }

    /// The selected deleted item.
    pub(crate) fn selected_hidden(&self) -> Option<HiddenItem> {
        let index = selection(&self.deleted)?;
        self.shown.hidden.borrow().get(index).cloned()
    }

    /// The name typed for this computer.
    pub(crate) fn name_text(&self) -> String {
        self.name.text().to_string()
    }

    /// Whether received items are to be written to the clipboard (the check box).
    pub(crate) fn writes_back(&self) -> bool {
        self.write_back.is_active()
    }

    /// Whether clearing the history clears the other devices (the check box).
    pub(crate) fn clears_everywhere(&self) -> bool {
        self.clear.is_active()
    }
}
