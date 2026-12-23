//! Images pinned to the screen: borderless windows above the others. Drag one to move it, turn
//! the wheel to zoom, double-click or press Esc to close it; a right click offers Copy and Close.
//! Each window owns its image and frees it when it closes.

use std::cell::RefCell;
use std::ptr::{null, null_mut};

use cy_ffi::{ImageFormat, PasteRepresentation};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT, SetStretchBltMode, StretchDIBits,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    GetClientRect, GetWindowLongPtrW, GetWindowRect, LoadCursorW, MoveWindow, RegisterClassExW,
    SetForegroundWindow, SetWindowLongPtrW, ShowWindow, TrackPopupMenu, WNDCLASSEXW,
};

use super::capture::bitmap_info;
use super::clipboard;
use super::consts::{
    GWLP_USERDATA, IDC_ARROW, MB_ICONERROR, MB_ICONINFORMATION, MF_STRING, SW_SHOW, TPM_NONOTIFY,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_KEYDOWN, WM_TEXT_FOUND, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};
use super::dialogs::{local_time, save_path};
use super::ocr::{self, Recognized};
use super::system::{cursor, instance, message as message_box, work_area};
use crate::image::Rgba;
use crate::input::vk;
use crate::paste;
use crate::pin::{anchored, size, zoomed};
use crate::saving::screenshot_name;
use crate::strings::Strings;
use crate::text::wide;

/// The pin windows' class, by which the screenshot run finds one.
pub(crate) const CLASS: &str = "SupercyPin";
const WM_PAINT: u32 = 0x000F;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_NCDESTROY: u32 = 0x0082;
const WM_NCHITTEST: u32 = 0x0084;
const WM_NCLBUTTONDBLCLK: u32 = 0x00A3;
const WM_NCRBUTTONUP: u32 = 0x00A5;
const WM_MOUSEWHEEL: u32 = 0x020A;
/// `HTCAPTION`: the whole pin moves like a title bar.
const HTCAPTION: LRESULT = 2;
/// `HALFTONE`: smooth scaling.
const HALFTONE: i32 = 4;
const SRCCOPY: u32 = 0x00CC_0020;
const DIB_RGB_COLORS: u32 = 0;
const COPY_ID: usize = 1;
const CLOSE_ID: usize = 2;
const COPY_TEXT_ID: usize = 3;
const SAVE_ID: usize = 4;

/// What one pin keeps.
struct Pin {
    /// Top-down BGRA rows, as GDI draws them.
    bgra: Vec<u8>,
    width: u32,
    height: u32,
    /// The image as PNG, for Copy.
    png: Vec<u8>,
    zoom: f32,
    strings: &'static Strings,
    /// Text recognition under way for Copy Text.
    jobs: ocr::Jobs,
}

/// Pins `image` (encoded as `png`) with its left-top corner at `at`, or in the middle of the
/// screen with the pointer; false when the window could not be made.
pub fn open(image: &Rgba, png: Vec<u8>, at: Option<(i32, i32)>, strings: &'static Strings) -> bool {
    let (Ok(width), Ok(height)) = (i32::try_from(image.width), i32::try_from(image.height)) else {
        return false;
    };
    let (x, y) = at.unwrap_or_else(|| {
        let area = work_area(cursor());
        (
            (area.left + area.right - width) / 2,
            (area.top + area.bottom - height) / 2,
        )
    });
    let bgra = image
        .pixels
        .chunks_exact(4)
        .flat_map(|pixel| [pixel[2], pixel[1], pixel[0], pixel[3]])
        .collect();
    let pin = Box::new(RefCell::new(Pin {
        bgra,
        width: image.width,
        height: image.height,
        png,
        zoom: 1.0,
        strings,
        jobs: ocr::Jobs::default(),
    }));
    let class = register();
    let title = wide("Supercy");
    // SAFETY: the class is registered; the pin's box is handed to the window, which frees it
    // on WM_NCDESTROY (or here, when the window was not made).
    unsafe {
        let window = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            x,
            y,
            width,
            height,
            null_mut(),
            null_mut(),
            instance(),
            null(),
        );
        if window.is_null() {
            return false;
        }
        SetWindowLongPtrW(window, GWLP_USERDATA, Box::into_raw(pin) as isize);
        ShowWindow(window, SW_SHOW);
        SetForegroundWindow(window);
    }
    true
}

fn register() -> Vec<u16> {
    let class = wide(CLASS);
    let description = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(window_proc),
        hInstance: instance(),
        // SAFETY: a null instance with a predefined id loads a system cursor.
        hCursor: unsafe { LoadCursorW(null_mut(), IDC_ARROW as *const u16) },
        lpszClassName: class.as_ptr(),
        ..WNDCLASSEXW::default()
    };
    // SAFETY: registering again only fails, harmlessly.
    unsafe { RegisterClassExW(&raw const description) };
    class
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: the pointer is 0 or this window's own pin, freed only on WM_NCDESTROY below.
    let cell =
        unsafe { (GetWindowLongPtrW(window, GWLP_USERDATA) as *const RefCell<Pin>).as_ref() };
    if let Some(cell) = cell
        && let Some(result) = handle(cell, window, message, wparam, lparam)
    {
        return result;
    }
    // SAFETY: the default handling of a message for our window.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

/// One message for a pin. Menus and message boxes run their own message loops, so they are shown
/// without holding the pin borrowed; a message arriving meanwhile gets the default handling.
fn handle(
    cell: &RefCell<Pin>,
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    match message {
        WM_NCDESTROY => {
            // SAFETY: the box made in `open`, freed once; the pointer is cleared first and the
            // window gets no message after this one.
            unsafe {
                let raw = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut RefCell<Pin>;
                SetWindowLongPtrW(window, GWLP_USERDATA, 0);
                drop(Box::from_raw(raw));
            }
            None
        }
        WM_NCHITTEST => Some(HTCAPTION),
        WM_ERASEBKGND => Some(1),
        WM_PAINT => {
            let pin = cell.try_borrow().ok()?;
            paint(&pin, window);
            Some(0)
        }
        WM_MOUSEWHEEL => {
            let mut pin = cell.try_borrow_mut().ok()?;
            zoom(&mut pin, window, (wparam >> 16) as u16 as i16, lparam);
            Some(0)
        }
        WM_NCLBUTTONDBLCLK => {
            close(window);
            Some(0)
        }
        WM_KEYDOWN if wparam as u32 == vk::ESCAPE => {
            close(window);
            Some(0)
        }
        WM_NCRBUTTONUP => {
            menu(cell, window);
            Some(0)
        }
        WM_TEXT_FOUND => {
            let (found, strings) = {
                let mut pin = cell.try_borrow_mut().ok()?;
                (pin.jobs.finish(wparam)?, pin.strings)
            };
            match found {
                Recognized::Text(text) => {
                    let outputs = paste::outputs(&[PasteRepresentation::PlainText { text }], true);
                    clipboard::write(window, &outputs);
                }
                Recognized::Nothing => {
                    message_box(strings.app_name, strings.no_text_found, MB_ICONINFORMATION);
                }
            }
            Some(0)
        }
        _ => None,
    }
}

fn close(window: HWND) {
    // SAFETY: our own window.
    unsafe { DestroyWindow(window) };
}

fn paint(pin: &Pin, window: HWND) {
    let info = bitmap_info(pin.width as i32, pin.height as i32);
    let mut client = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let mut paint = PAINTSTRUCT::default();
    // SAFETY: painting our own window between BeginPaint and EndPaint; the pixels match `info`.
    unsafe {
        GetClientRect(window, &raw mut client);
        let dc = BeginPaint(window, &raw mut paint);
        SetStretchBltMode(dc, HALFTONE);
        StretchDIBits(
            dc,
            0,
            0,
            client.right,
            client.bottom,
            0,
            0,
            pin.width as i32,
            pin.height as i32,
            pin.bgra.as_ptr().cast(),
            &raw const info,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
        EndPaint(window, &raw const paint);
    }
}

/// Zooms by a wheel turn, keeping the point under the pointer in place.
fn zoom(pin: &mut Pin, window: HWND, delta: i16, lparam: LPARAM) {
    let mut frame = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: `frame` is a valid out pointer.
    unsafe { GetWindowRect(window, &raw mut frame) };
    pin.zoom = zoomed(pin.zoom, delta);
    let new = size(pin.width, pin.height, pin.zoom);
    // The wheel reports the pointer in screen coordinates.
    let pointer = (
        i32::from((lparam & 0xFFFF) as u16 as i16) - frame.left,
        i32::from(((lparam >> 16) & 0xFFFF) as u16 as i16) - frame.top,
    );
    let old = (frame.right - frame.left, frame.bottom - frame.top);
    let (x, y) = anchored((frame.left, frame.top), pointer, old, new);
    // SAFETY: our own window.
    unsafe {
        MoveWindow(window, x, y, new.0, new.1, 1);
        InvalidateRect(window, null(), 0);
    }
}

/// The right-click menu: Copy puts the image on the clipboard (the history records it as a copy),
/// Copy Text reads the text in it, Close closes the pin.
fn menu(cell: &RefCell<Pin>, window: HWND) {
    let Ok(strings) = cell.try_borrow().map(|pin| pin.strings) else {
        return;
    };
    let (copy, copy_text, close_label) = (
        wide(strings.copy),
        wide(strings.copy_text),
        wide(strings.close),
    );
    let save_label = wide(strings.save_as);
    let point = cursor();
    // SAFETY: the menu is created, shown modally and destroyed here; labels live for the call.
    let chosen = unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        AppendMenuW(menu, MF_STRING, COPY_ID, copy.as_ptr());
        AppendMenuW(menu, MF_STRING, COPY_TEXT_ID, copy_text.as_ptr());
        AppendMenuW(menu, MF_STRING, SAVE_ID, save_label.as_ptr());
        AppendMenuW(menu, MF_STRING, CLOSE_ID, close_label.as_ptr());
        SetForegroundWindow(window);
        let chosen = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            point.x,
            point.y,
            0,
            window,
            null(),
        );
        DestroyMenu(menu);
        chosen
    };
    let Ok(mut pin) = cell.try_borrow_mut() else {
        return;
    };
    match usize::try_from(chosen) {
        Ok(COPY_ID) => {
            let picture = PasteRepresentation::Image {
                format: ImageFormat::Png,
                width: pin.width,
                height: pin.height,
                bytes: pin.png.clone(),
            };
            clipboard::write(window, &paste::outputs(&[picture], false));
        }
        Ok(COPY_TEXT_ID) => {
            let pixels = pin
                .bgra
                .chunks_exact(4)
                .flat_map(|pixel| [pixel[2], pixel[1], pixel[0], pixel[3]])
                .collect();
            let image = Rgba {
                width: pin.width,
                height: pin.height,
                pixels,
            };
            pin.jobs.start(image, window);
        }
        Ok(SAVE_ID) => {
            let png = pin.png.clone();
            // The dialog runs its own message loop: the pin is not held meanwhile.
            drop(pin);
            save(window, &png, strings);
        }
        Ok(CLOSE_ID) => {
            drop(pin);
            close(window);
        }
        _ => {}
    }
}

/// Asks where to save the pin's image and writes it there.
fn save(window: HWND, png: &[u8], strings: &Strings) {
    let name = screenshot_name(local_time());
    let Some(path) = save_path(window, &name, strings.png_image, "*.png", "png") else {
        return;
    };
    if let Err(error) = std::fs::write(&path, png) {
        message_box(
            strings.app_name,
            &format!("{}\n\n{error}", strings.save_failed),
            MB_ICONERROR,
        );
    }
}
