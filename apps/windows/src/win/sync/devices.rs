//! The devices window: the group's devices with what can be done with each, this PC's name, the
//! items other devices deleted here, the two sync settings and leaving sync. It only shows
//! things; `app` decides what they do.

use std::ptr::null_mut;

use cy_ffi::{HiddenItem, Settings, SyncDevice};
use windows_sys::Win32::Foundation::HWND;

use super::controls::{
    Form, enable, fill_list, is_checked, place, selection, set_checked, set_text, text,
};
use crate::strings::Strings;
use crate::sync::devices::{actions, hidden_row, row};
use crate::win::consts::{
    BS_AUTOCHECKBOX, ES_AUTOHSCROLL, LBS_NOINTEGRALHEIGHT, LBS_NOTIFY, WS_EX_CLIENTEDGE, WS_VSCROLL,
};

/// Control ids, as `WM_COMMAND` reports them.
pub const DEVICE_LIST: usize = 201;
pub const CONFIRM: usize = 202;
pub const RESUME: usize = 203;
pub const REMOVE: usize = 204;
pub const NAME: usize = 205;
pub const RENAME: usize = 206;
pub const DELETED_LIST: usize = 207;
pub const RESTORE: usize = 208;
pub const WRITE_BACK: usize = 209;
pub const CLEAR_EVERYWHERE: usize = 210;
pub const LEAVE: usize = 211;
pub const CLOSE: usize = 212;

/// Sizes at 96 dpi.
const WIDTH: i32 = 640;
const HEIGHT: i32 = 600;
const MARGIN: i32 = 12;
const LINE: i32 = 20;
const FIELD: i32 = 24;
const BUTTON_WIDTH: i32 = 110;
const BUTTON_HEIGHT: i32 = 26;
const GAP: i32 = 8;
const DEVICES_HEIGHT: i32 = 150;
const DELETED_HEIGHT: i32 = 110;

/// The window, its controls and what they list.
pub struct DevicesWindow {
    form: Form,
    status: HWND,
    list: HWND,
    confirm: HWND,
    resume: HWND,
    remove: HWND,
    name: HWND,
    rename: HWND,
    deleted: HWND,
    restore: HWND,
    write_back: HWND,
    clear: HWND,
    leave: HWND,
    devices: Vec<SyncDevice>,
    hidden: Vec<HiddenItem>,
}

impl DevicesWindow {
    /// Opens the window (empty until [`DevicesWindow::show`]).
    pub fn open(class: &[u16], app: isize, strings: &Strings) -> Option<Self> {
        let sync = &strings.sync;
        let form = Form::open(class, app, sync.devices_title, WIDTH, HEIGHT)?;
        let list_style = WS_VSCROLL | LBS_NOTIFY | LBS_NOINTEGRALHEIGHT;
        let status = form.control("STATIC", "", 0, 0, 0);
        let list = form.tab_control("LISTBOX", "", list_style, WS_EX_CLIENTEDGE, DEVICE_LIST);
        let confirm = form.tab_control("BUTTON", sync.confirm, 0, 0, CONFIRM);
        let resume = form.tab_control("BUTTON", sync.resume, 0, 0, RESUME);
        let remove = form.tab_control("BUTTON", sync.remove, 0, 0, REMOVE);
        let name_label = form.control("STATIC", sync.name_label, 0, 0, 0);
        let name = form.tab_control("EDIT", "", ES_AUTOHSCROLL, WS_EX_CLIENTEDGE, NAME);
        let rename = form.tab_control("BUTTON", sync.rename, 0, 0, RENAME);
        let deleted_label = form.control("STATIC", sync.recently_deleted, 0, 0, 0);
        let deleted = form.tab_control("LISTBOX", "", list_style, WS_EX_CLIENTEDGE, DELETED_LIST);
        let restore = form.tab_control("BUTTON", sync.restore, 0, 0, RESTORE);
        let write_back =
            form.tab_control("BUTTON", sync.write_back, BS_AUTOCHECKBOX, 0, WRITE_BACK);
        let risk = form.control("STATIC", sync.write_back_risk, 0, 0, 0);
        let clear = form.tab_control(
            "BUTTON",
            sync.clear_everywhere,
            BS_AUTOCHECKBOX,
            0,
            CLEAR_EVERYWHERE,
        );
        let leave = form.tab_control("BUTTON", sync.leave, 0, 0, LEAVE);
        let close = form.tab_control("BUTTON", strings.close, 0, 0, CLOSE);

        let s = |size| form.scale(size);
        let (margin, gap) = (s(MARGIN), s(GAP));
        let inner = form.client_width() - 2 * margin;
        let (button_width, button_height) = (s(BUTTON_WIDTH), s(BUTTON_HEIGHT));
        let mut y = margin;
        place(status, margin, y, inner, s(LINE));
        y += s(LINE) + gap;
        place(list, margin, y, inner, s(DEVICES_HEIGHT));
        y += s(DEVICES_HEIGHT) + gap;
        for (index, button) in [confirm, resume, remove].into_iter().enumerate() {
            let x = margin + index as i32 * (button_width + gap);
            place(button, x, y, button_width, button_height);
        }
        y += button_height + 2 * gap;
        let label_width = s(BUTTON_WIDTH);
        place(name_label, margin, y + s(3), label_width, s(LINE));
        let field_width = inner - label_width - button_width - 2 * gap;
        place(name, margin + label_width + gap, y, field_width, s(FIELD));
        place(
            rename,
            margin + inner - button_width,
            y,
            button_width,
            button_height,
        );
        y += button_height + 2 * gap;
        place(deleted_label, margin, y, inner, s(LINE));
        y += s(LINE);
        place(deleted, margin, y, inner, s(DELETED_HEIGHT));
        y += s(DELETED_HEIGHT) + gap;
        place(restore, margin, y, button_width, button_height);
        y += button_height + 2 * gap;
        place(write_back, margin, y, inner, s(LINE));
        y += s(LINE);
        place(risk, margin + s(18), y, inner - s(18), s(LINE));
        y += s(LINE) + gap;
        place(clear, margin, y, inner, s(LINE));
        y += s(LINE) + 2 * gap;
        place(leave, margin, y, button_width, button_height);
        place(
            close,
            margin + inner - button_width,
            y,
            button_width,
            button_height,
        );

        let window = Self {
            form,
            status,
            list,
            confirm,
            resume,
            remove,
            name,
            rename,
            deleted,
            restore,
            write_back,
            clear,
            leave,
            devices: Vec::new(),
            hidden: Vec::new(),
        };
        window.form.show(list);
        Some(window)
    }

    /// Whether `window` is this window.
    pub fn is(&self, window: HWND) -> bool {
        self.form.window() == window
    }

    /// The window, to own the questions asked about it.
    pub fn window(&self) -> HWND {
        self.form.window()
    }

    /// Brings the window to the front.
    pub fn focus(&self) {
        self.form.show(null_mut());
    }

    /// Shows `devices`, the `hidden` items and the settings; `status` is sync's state in a line
    /// (or what to do first), `name` this PC's name when the field is to be filled.
    #[allow(
        clippy::too_many_arguments,
        reason = "everything the window shows at once"
    )]
    pub fn show(
        &mut self,
        status: &str,
        devices: Vec<SyncDevice>,
        hidden: Vec<HiddenItem>,
        settings: Option<&Settings>,
        name: Option<&str>,
        now_ms: u64,
        strings: &Strings,
    ) {
        let sync = &strings.sync;
        set_text(self.status, status);
        let selected_id = self
            .selected_device()
            .map(|device| device.device_id.clone());
        let rows: Vec<String> = devices
            .iter()
            .map(|device| row(device, now_ms, sync))
            .collect();
        let selected =
            selected_id.and_then(|id| devices.iter().position(|device| device.device_id == id));
        fill_list(self.list, &rows, sync.not_set_up_hint, selected);
        self.devices = devices;
        let hidden_rows: Vec<String> = hidden
            .iter()
            .map(|item| hidden_row(item, now_ms, sync, strings.image))
            .collect();
        fill_list(self.deleted, &hidden_rows, sync.nothing_deleted, None);
        self.hidden = hidden;
        if let Some(name) = name {
            set_text(self.name, name);
        }
        let set_up = !self.devices.is_empty();
        enable(self.name, set_up);
        enable(self.rename, set_up);
        enable(self.leave, set_up);
        if let Some(settings) = settings {
            set_checked(self.write_back, settings.sync_write_to_clipboard);
            set_checked(self.clear, settings.sync_clear);
        }
        self.update_actions();
    }

    /// Offers what can be done with the selected device and the selected deleted item.
    pub fn update_actions(&self) {
        let offered = actions(self.selected_device());
        enable(self.confirm, offered.confirm);
        enable(self.resume, offered.resume);
        enable(self.remove, offered.remove);
        enable(self.restore, self.selected_hidden().is_some());
    }

    /// The selected device.
    pub fn selected_device(&self) -> Option<&SyncDevice> {
        selection(self.list).and_then(|row| self.devices.get(row))
    }

    /// The selected deleted item.
    pub fn selected_hidden(&self) -> Option<&HiddenItem> {
        selection(self.deleted).and_then(|row| self.hidden.get(row))
    }

    /// The name typed for this PC.
    pub fn name_text(&self) -> String {
        text(self.name)
    }

    /// Whether received items are to be written to the clipboard (the check box).
    pub fn writes_back(&self) -> bool {
        is_checked(self.write_back)
    }

    /// Whether clearing the history clears the other devices (the check box).
    pub fn clears_everywhere(&self) -> bool {
        is_checked(self.clear)
    }
}
