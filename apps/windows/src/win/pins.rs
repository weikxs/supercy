//! Images pinned to the screen: borderless windows above the others. Drag one to move it, turn
//! the wheel to zoom, double-click or press Esc to close it; a right click offers Copy and Close.
//! Each window owns its image and frees it when it closes.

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
    GWLP_USERDATA, IDC_ARROW, MF_STRING, SW_SHOW, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    WM_KEYDOWN, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use super::ocr;
use super::system::{cursor, instance, work_area};
use crate::image::Rgba;
use crate::input::vk;
use crate::paste;
use crate::pin::{anchored, size, zoomed};
use crate::strings::Strings;
use crate::text::wide;

const CLASS: &str = "SupercyPin";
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
    /// The app window, which receives recognised text.
    app: HWND,
}

/// Pins `image` (encoded as `png`) with its left-top corner at `at`, or in the middle of the
/// screen with the pointer; false when the window could not be made.
pub fn open(
    image: &Rgba,
    png: Vec<u8>,
    at: Option<(i32, i32)>,
    strings: &'static Strings,
    app: HWND,
) -> bool {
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
    let pin = Box::new(Pin {
        bgra,
        width: image.width,
        height: image.height,
        png,
        zoom: 1.0,
        strings,
        app,
    });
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
    // SAFETY: the pointer is 0 or this window's own `Pin`, freed only on WM_NCDESTROY below.
    let pin = unsafe { (GetWindowLongPtrW(window, GWLP_USERDATA) as *mut Pin).as_mut() };
    if let Some(pin) = pin {
        match message {
            WM_NCDESTROY => {
                // SAFETY: the box made in `open`, freed once; the pointer is cleared first.
                unsafe {
                    SetWindowLongPtrW(window, GWLP_USERDATA, 0);
                    drop(Box::from_raw(std::ptr::from_mut(pin)));
                }
            }
            WM_NCHITTEST => return HTCAPTION,
            WM_ERASEBKGND => return 1,
            WM_PAINT => {
                paint(pin, window);
                return 0;
            }
            WM_MOUSEWHEEL => {
                zoom(pin, window, (wparam >> 16) as u16 as i16, lparam);
                return 0;
            }
            WM_NCLBUTTONDBLCLK => {
                close(window);
                return 0;
            }
            WM_KEYDOWN if wparam as u32 == vk::ESCAPE => {
                close(window);
                return 0;
            }
            WM_NCRBUTTONUP => {
                menu(pin, window);
                return 0;
            }
            _ => {}
        }
    }
    // SAFETY: the default handling of a message for our window.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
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

/// The right-click menu: Copy puts the image on the clipboard (the history records it as a copy).
fn menu(pin: &Pin, window: HWND) {
    let (copy, close_label) = (wide(pin.strings.copy), wide(pin.strings.close));
    let copy_text = wide(pin.strings.copy_text);
    let point = cursor();
    // SAFETY: the menu is created, shown modally and destroyed here; labels live for the call.
    let chosen = unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        AppendMenuW(menu, MF_STRING, COPY_ID, copy.as_ptr());
        AppendMenuW(menu, MF_STRING, COPY_TEXT_ID, copy_text.as_ptr());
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
            ocr::recognize_later(image, pin.app);
        }
        Ok(CLOSE_ID) => close(window),
        _ => {}
    }
}
