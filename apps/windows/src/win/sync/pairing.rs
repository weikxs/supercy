//! The pairing window: this PC's name, the QR code and the code to type on the other device
//! (adding) or the field for the other device's code (joining), what happens, the check code
//! with "They match" and "They don't match", and the result. It only shows things; `app`
//! decides what they do.

use std::ptr::null_mut;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject, HBITMAP};
use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

use super::controls::{Form, enable, fill_list, place, selection, set_text, show, text};
use crate::strings::Strings;
use crate::sync::pairing::{Pairing, Role, Stage};
use crate::sync::qr::Modules;
use crate::win::consts::{
    ES_AUTOHSCROLL, IMAGE_BITMAP, LBS_NOINTEGRALHEIGHT, LBS_NOTIFY, SS_BITMAP, STM_SETIMAGE,
    WS_EX_CLIENTEDGE, WS_VSCROLL,
};

/// Control ids, as `WM_COMMAND` reports them.
pub const NAME: usize = 301;
pub const CODE: usize = 302;
pub const START: usize = 303;
pub const WINDOWS: usize = 304;
pub const MATCH: usize = 305;
pub const DIFFER: usize = 306;
pub const TURN_ON: usize = 307;
pub const CANCEL: usize = 308;

/// Sizes at 96 dpi.
const WIDTH: i32 = 480;
const HEIGHT: i32 = 690;
const MARGIN: i32 = 12;
const LINE: i32 = 20;
const FIELD: i32 = 24;
const GAP: i32 = 8;
const BUTTON_WIDTH: i32 = 130;
const BUTTON_HEIGHT: i32 = 26;
/// The side of the QR code's square.
const QR_SIDE: i32 = 260;
/// Room for the check code, the full fingerprint and a warning.
const STATUS_HEIGHT: i32 = 180;
const WINDOWS_HEIGHT: i32 = 80;

/// The window and its controls.
pub struct PairingWindow {
    form: Form,
    name: HWND,
    code: HWND,
    start: HWND,
    qr: HWND,
    /// The QR code's pixels; null when none is shown. Deleted when replaced or dropped.
    bitmap: HBITMAP,
    qr_pixels: i32,
    status: HWND,
    windows: HWND,
    matches: HWND,
    differs: HWND,
    turn_on: HWND,
    cancel: HWND,
}

impl PairingWindow {
    /// Opens the window for `role`, with `name` offered as this PC's name.
    pub fn open(
        class: &[u16],
        app: isize,
        role: Role,
        name: &str,
        strings: &Strings,
    ) -> Option<Self> {
        let sync = &strings.sync;
        let title = match role {
            Role::Add => sync.add_title,
            Role::Join => sync.join_title,
        };
        let form = Form::open(class, app, title, WIDTH, HEIGHT)?;
        let start_label = match role {
            Role::Add => sync.show_code,
            Role::Join => sync.join,
        };
        let name_label = form.control("STATIC", sync.name_label, 0, 0, 0);
        let name_field = form.tab_control("EDIT", name, ES_AUTOHSCROLL, WS_EX_CLIENTEDGE, NAME);
        let code_label = form.control("STATIC", sync.code_label, 0, 0, 0);
        let code = form.tab_control("EDIT", "", ES_AUTOHSCROLL, WS_EX_CLIENTEDGE, CODE);
        let start = form.tab_control("BUTTON", start_label, 0, 0, START);
        let qr = form.control("STATIC", "", SS_BITMAP, 0, 0);
        let status = form.control("STATIC", "", 0, 0, 0);
        let list_style = WS_VSCROLL | LBS_NOTIFY | LBS_NOINTEGRALHEIGHT;
        let windows = form.tab_control("LISTBOX", "", list_style, WS_EX_CLIENTEDGE, WINDOWS);
        let matches = form.tab_control("BUTTON", sync.they_match, 0, 0, MATCH);
        let differs = form.tab_control("BUTTON", sync.they_differ, 0, 0, DIFFER);
        let turn_on = form.tab_control("BUTTON", sync.turn_on, 0, 0, TURN_ON);
        let cancel = form.tab_control("BUTTON", sync.cancel, 0, 0, CANCEL);

        let s = |size| form.scale(size);
        let (margin, gap) = (s(MARGIN), s(GAP));
        let inner = form.client_width() - 2 * margin;
        let (button_width, button_height) = (s(BUTTON_WIDTH), s(BUTTON_HEIGHT));
        let mut y = margin;
        place(name_label, margin, y, inner, s(LINE));
        y += s(LINE);
        place(name_field, margin, y, inner, s(FIELD));
        y += s(FIELD) + gap;
        let joining = role == Role::Join;
        show(code_label, joining);
        show(code, joining);
        if joining {
            place(code_label, margin, y, inner, s(LINE));
            y += s(LINE);
            place(code, margin, y, inner, s(FIELD));
            y += s(FIELD) + gap;
        }
        place(start, margin, y, button_width, button_height);
        y += button_height + gap;
        let qr_pixels = s(QR_SIDE).min(inner);
        place(
            qr,
            margin + (inner - qr_pixels) / 2,
            y,
            qr_pixels,
            qr_pixels,
        );
        if joining {
            show(qr, false);
            place(windows, margin, y, inner, s(WINDOWS_HEIGHT));
            y += s(WINDOWS_HEIGHT) + gap;
        } else {
            show(windows, false);
            y += qr_pixels + gap;
        }
        place(status, margin, y, inner, s(STATUS_HEIGHT));
        y += s(STATUS_HEIGHT) + gap;
        place(matches, margin, y, button_width, button_height);
        place(
            differs,
            margin + button_width + gap,
            y,
            button_width,
            button_height,
        );
        place(turn_on, margin, y, button_width, button_height);
        place(
            cancel,
            margin + inner - button_width,
            y,
            button_width,
            button_height,
        );

        let window = Self {
            form,
            name: name_field,
            code,
            start,
            qr,
            bitmap: null_mut(),
            qr_pixels,
            status,
            windows,
            matches,
            differs,
            turn_on,
            cancel,
        };
        window.form.show(if joining { code } else { start });
        Some(window)
    }

    /// Whether `window` is this window.
    pub fn is(&self, window: HWND) -> bool {
        self.form.window() == window
    }

    /// Brings the window to the front.
    pub fn focus(&self) {
        self.form.show(null_mut());
    }

    /// The name typed for this PC.
    pub fn name_text(&self) -> String {
        text(self.name)
    }

    /// The code (or QR text) typed or pasted from the other device.
    pub fn code_text(&self) -> String {
        text(self.code)
    }

    /// The row chosen in the list of windows found.
    pub fn chosen_row(&self) -> Option<usize> {
        selection(self.windows)
    }

    /// Shows `modules` as the QR code, or removes it.
    pub fn set_qr(&mut self, modules: Option<&Modules>) {
        let bitmap = modules.map_or(null_mut(), |modules| {
            let scale = modules.scale_for(usize::try_from(self.qr_pixels).unwrap_or(1));
            let (side, pixels) = modules.pixels(scale);
            // SAFETY: `pixels` holds side × side 32-bit pixels for the call; the bitmap is
            // deleted when replaced or dropped.
            unsafe { CreateBitmap(side as i32, side as i32, 1, 32, pixels.as_ptr().cast()) }
        });
        // SAFETY: the static control shows the new bitmap (or none) and hands back the old one,
        // which is ours to delete; null deletes nothing.
        unsafe {
            SendMessageW(self.qr, STM_SETIMAGE, IMAGE_BITMAP, bitmap as isize);
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap);
            }
        }
        self.bitmap = bitmap;
        show(self.qr, !bitmap.is_null());
    }

    /// Shows where `pairing` stands at `now_ms`; `sync_off` offers to switch sync on after it
    /// paired.
    pub fn render(&mut self, pairing: &Pairing, now_ms: u64, sync_off: bool, strings: &Strings) {
        let sync = &strings.sync;
        let controls = pairing.controls();
        if !matches!(pairing.stage(), Stage::Open { .. }) && !self.bitmap.is_null() {
            // The QR code holds the pairing secret: it goes as soon as the window closes.
            self.set_qr(None);
        }
        set_text(self.status, &pairing.status(now_ms, sync));
        enable(self.name, controls.can_start);
        enable(self.code, controls.can_start);
        enable(self.start, controls.can_start);
        let joining = pairing.role() == Role::Join;
        show(self.windows, joining && controls.choosing);
        if controls.choosing {
            let rows = pairing.window_rows(sync);
            let chosen = self.chosen_row().or(Some(0));
            fill_list(self.windows, &rows, "", chosen);
        }
        show(self.matches, controls.can_answer);
        show(self.differs, controls.can_answer);
        let paired = matches!(pairing.stage(), Stage::Paired(_));
        show(self.turn_on, paired && sync_off && !controls.can_answer);
        set_text(
            self.cancel,
            if controls.can_cancel {
                sync.cancel
            } else {
                strings.close
            },
        );
    }

    /// Updates only the status text (the countdown).
    pub fn tick(&self, pairing: &Pairing, now_ms: u64, strings: &Strings) {
        set_text(self.status, &pairing.status(now_ms, &strings.sync));
    }
}

impl Drop for PairingWindow {
    fn drop(&mut self) {
        // The static control does not delete the image it was given: take it back and delete it
        // before the window goes.
        self.set_qr(None);
    }
}
