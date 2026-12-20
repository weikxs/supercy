//! Taking a screenshot: the whole desktop is frozen into an image, shown full screen, and the
//! user drags out an area (Enter takes everything, Esc or a right click cancels).

use std::cell::RefCell;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
    CreatePen, DeleteDC, DeleteObject, EndPaint, GetDC, GetDIBits, GetStockObject, HBITMAP, HDC,
    HGDIOBJ, HPEN, InvalidateRect, PAINTSTRUCT, Rectangle, ReleaseDC, SelectObject,
    SetDIBitsToDevice,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetSystemMetrics, GetWindowLongPtrW, LoadCursorW, MSG, PostQuitMessage, RegisterClassExW,
    SetForegroundWindow, SetWindowLongPtrW, ShowWindow, TranslateMessage, WNDCLASSEXW,
};

use super::consts::{
    GWLP_USERDATA, SW_SHOW, WM_KEYDOWN, WM_LBUTTONUP, WM_RBUTTONUP, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};
use super::system::{held_keys, instance};
use crate::capture::{Area, Frozen, Point};
use crate::input::vk;
use crate::repaint::{Bounds, changed};
use crate::text::wide;

const CLASS: &str = "SupercyCapture";
const SM_XVIRTUALSCREEN: i32 = 76;
const SM_YVIRTUALSCREEN: i32 = 77;
const SM_CXVIRTUALSCREEN: i32 = 78;
const SM_CYVIRTUALSCREEN: i32 = 79;
/// `SRCCOPY | CAPTUREBLT`: copy the screen, layered windows included.
const COPY_SCREEN: u32 = 0x00CC_0020 | 0x4000_0000;
const SRCCOPY: u32 = 0x00CC_0020;
const DIB_RGB_COLORS: u32 = 0;
const PS_SOLID: i32 = 0;
const NULL_BRUSH: i32 = 5;
/// The selection's outline: 2 px of blue (COLORREF is 0x00BBGGRR).
const OUTLINE_WIDTH: i32 = 2;
const OUTLINE_COLOR: u32 = 0x00FF_7A00;
const IDC_CROSS: usize = 32515;
const WM_PAINT: u32 = 0x000F;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;

/// The whole virtual desktop (every monitor), as it is now.
pub fn grab() -> Option<Frozen> {
    // SAFETY: plain metrics.
    let bounds = unsafe {
        Area {
            x: GetSystemMetrics(SM_XVIRTUALSCREEN),
            y: GetSystemMetrics(SM_YVIRTUALSCREEN),
            width: GetSystemMetrics(SM_CXVIRTUALSCREEN),
            height: GetSystemMetrics(SM_CYVIRTUALSCREEN),
        }
    };
    if bounds.width <= 0 || bounds.height <= 0 {
        return None;
    }
    let mut bgra = vec![0u8; bounds.width as usize * bounds.height as usize * 4];
    let mut info = bitmap_info(bounds.width, bounds.height);
    // SAFETY: every GDI object made here is selected out and deleted before returning; `bgra`
    // holds the full top-down 32-bit image `info` describes.
    let copied = unsafe {
        let screen = GetDC(null_mut());
        let memory = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, bounds.width, bounds.height);
        let previous = SelectObject(memory, bitmap);
        let blitted = BitBlt(
            memory,
            0,
            0,
            bounds.width,
            bounds.height,
            screen,
            bounds.x,
            bounds.y,
            COPY_SCREEN,
        ) != 0;
        SelectObject(memory, previous);
        let rows = GetDIBits(
            memory,
            bitmap,
            0,
            bounds.height as u32,
            bgra.as_mut_ptr().cast(),
            &raw mut info,
            DIB_RGB_COLORS,
        );
        DeleteObject(bitmap);
        DeleteDC(memory);
        ReleaseDC(null_mut(), screen);
        blitted && rows == bounds.height
    };
    copied.then_some(Frozen { bounds, bgra })
}

/// A 32-bit top-down bitmap of `width` × `height` pixels.
pub fn bitmap_info(width: i32, height: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // Negative: rows from the top.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: 0,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        ..BITMAPINFO::default()
    }
}

/// What to do with the chosen area, from the keys held when the mouse button was released.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    /// Copy it (no key held).
    Copy,
    /// Pin it to the screen (Shift).
    Pin,
    /// Copy the text in it (Ctrl).
    Read,
    /// Save it to a file (Alt).
    Save,
    /// Annotate it (Ctrl and Shift).
    Edit,
}

/// What the user chose.
pub struct Selected {
    pub area: Area,
    pub intent: Intent,
}

/// `MK_SHIFT` and `MK_CONTROL`: keys held with the mouse button.
const MK_SHIFT: usize = 0x4;
const MK_CONTROL: usize = 0x8;

/// Where the selection stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    /// Still dragging or waiting for a drag.
    Selecting,
    /// This area was chosen, for this.
    Taken(Area, Intent),
    /// Cancelled with Esc or a right click.
    Cancelled,
}

/// The selection under way, reached by the window procedure.
struct Selecting<'a> {
    frozen: &'a Frozen,
    /// The frozen screen in the display's own format, copied from on every paint; `None` when
    /// Windows had no memory for it (the pixels are then sent on every paint, as before).
    screen: Option<ScreenBitmap>,
    /// The selection's outline, made once.
    pen: OutlinePen,
    start: Option<Point>,
    current: Point,
    outcome: Outcome,
}

/// Shows `frozen` full screen and lets the user drag out an area; `None` when cancelled.
pub fn select(frozen: &Frozen) -> Option<Selected> {
    let class = register();
    let state = RefCell::new(Selecting {
        frozen,
        screen: ScreenBitmap::new(frozen),
        pen: OutlinePen::new(),
        start: None,
        current: Point::default(),
        outcome: Outcome::Selecting,
    });
    let bounds = frozen.bounds;
    let title = wide("Supercy");
    // SAFETY: the class is registered; the window is destroyed below, after which its pointer
    // to `state` (alive for this whole function) is never used again.
    let window = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            bounds.x,
            bounds.y,
            bounds.width,
            bounds.height,
            null_mut(),
            null_mut(),
            instance(),
            null(),
        )
    };
    if window.is_null() {
        return None;
    }
    // SAFETY: as above.
    unsafe {
        SetWindowLongPtrW(window, GWLP_USERDATA, (&raw const state) as isize);
        ShowWindow(window, SW_SHOW);
        SetForegroundWindow(window);
        SetFocus(window);
    }
    let mut msg = MSG::default();
    while state.borrow().outcome == Outcome::Selecting {
        // SAFETY: `msg` is a valid out pointer.
        let got = unsafe { GetMessageW(&raw mut msg, null_mut(), 0, 0) };
        if got <= 0 {
            // Quit was asked for meanwhile: pass it on to the app's own loop.
            // SAFETY: plain call.
            unsafe { PostQuitMessage(0) };
            break;
        }
        // SAFETY: `msg` came from GetMessageW.
        unsafe {
            TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        }
    }
    // SAFETY: our window, destroyed once; its pointer is cleared first.
    unsafe {
        SetWindowLongPtrW(window, GWLP_USERDATA, 0);
        DestroyWindow(window);
    }
    match state.into_inner().outcome {
        Outcome::Taken(area, intent) => Some(Selected { area, intent }),
        Outcome::Selecting | Outcome::Cancelled => None,
    }
}

fn register() -> Vec<u16> {
    let class = wide(CLASS);
    let description = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(window_proc),
        hInstance: instance(),
        // SAFETY: a null instance with a predefined id loads a system cursor.
        hCursor: unsafe { LoadCursorW(null_mut(), IDC_CROSS as *const u16) },
        lpszClassName: class.as_ptr(),
        ..WNDCLASSEXW::default()
    };
    // SAFETY: registering again only fails, harmlessly.
    unsafe { RegisterClassExW(&raw const description) };
    class
}

/// Client coordinates of a mouse message (signed: monitors left of or above the main one).
fn point_of(lparam: LPARAM, bounds: Area) -> Point {
    let x = i32::from((lparam & 0xFFFF) as u16 as i16);
    let y = i32::from(((lparam >> 16) & 0xFFFF) as u16 as i16);
    Point {
        x: x + bounds.x,
        y: y + bounds.y,
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: the pointer is 0 or the `RefCell` of `select`, alive while the window exists.
    let state =
        unsafe { (GetWindowLongPtrW(window, GWLP_USERDATA) as *const RefCell<Selecting>).as_ref() };
    if let Some(state) = state
        && let Ok(mut selecting) = state.try_borrow_mut()
        && let Some(result) = handle(&mut selecting, window, message, wparam, lparam)
    {
        return result;
    }
    // SAFETY: the default handling of a message for our window.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

fn handle(
    selecting: &mut Selecting,
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    let bounds = selecting.frozen.bounds;
    match message {
        WM_PAINT => paint(selecting, window),
        // The frozen image covers everything: no background to erase.
        WM_ERASEBKGND => return Some(1),
        WM_LBUTTONDOWN => {
            selecting.start = Some(point_of(lparam, bounds));
            selecting.current = point_of(lparam, bounds);
            // SAFETY: plain call on our window.
            unsafe { SetCapture(window) };
        }
        WM_MOUSEMOVE if selecting.start.is_some() => {
            let before = outline_bounds(selecting);
            selecting.current = point_of(lparam, bounds);
            // Only where the outline was and where it is now is drawn again.
            if let Some(area) = changed(before, outline_bounds(selecting)) {
                invalidate_area(window, area);
            }
        }
        WM_LBUTTONUP => {
            // SAFETY: plain call.
            unsafe { ReleaseCapture() };
            if let Some(start) = selecting.start.take() {
                let area = Area::between(start, point_of(lparam, bounds), bounds);
                if area.is_area() {
                    let both = MK_CONTROL | MK_SHIFT;
                    let intent = if wparam & both == both {
                        Intent::Edit
                    } else if held_keys().alt {
                        Intent::Save
                    } else if wparam & MK_CONTROL != 0 {
                        Intent::Read
                    } else if wparam & MK_SHIFT != 0 {
                        Intent::Pin
                    } else {
                        Intent::Copy
                    };
                    selecting.outcome = Outcome::Taken(area, intent);
                }
            }
            // SAFETY: plain call on our window.
            unsafe { InvalidateRect(window, null(), 0) };
        }
        WM_RBUTTONUP => selecting.outcome = Outcome::Cancelled,
        WM_KEYDOWN if wparam as u32 == vk::ESCAPE => selecting.outcome = Outcome::Cancelled,
        WM_KEYDOWN if wparam as u32 == vk::RETURN => {
            selecting.outcome = Outcome::Taken(bounds, Intent::Copy);
        }
        _ => return None,
    }
    Some(0)
}

/// Draws the frozen screen (the part Windows asks for) and the area being dragged out.
fn paint(selecting: &Selecting, window: HWND) {
    let bounds = selecting.frozen.bounds;
    let mut paint = PAINTSTRUCT::default();
    // SAFETY: painting our own window between BeginPaint and EndPaint; the pixels match `info`;
    // the cached pen is selected out again before returning.
    unsafe {
        let dc = BeginPaint(window, &raw mut paint);
        if let Some(screen) = &selecting.screen {
            let area = paint.rcPaint;
            BitBlt(
                dc,
                area.left,
                area.top,
                area.right - area.left,
                area.bottom - area.top,
                screen.memory,
                area.left,
                area.top,
                SRCCOPY,
            );
        } else {
            let info = bitmap_info(bounds.width, bounds.height);
            SetDIBitsToDevice(
                dc,
                0,
                0,
                bounds.width as u32,
                bounds.height as u32,
                0,
                0,
                0,
                bounds.height as u32,
                selecting.frozen.bgra.as_ptr().cast(),
                &raw const info,
                DIB_RGB_COLORS,
            );
        }
        if let Some(start) = selecting.start {
            let area = Area::between(start, selecting.current, bounds);
            let old_pen = SelectObject(dc, selecting.pen.0);
            let old_brush = SelectObject(dc, GetStockObject(NULL_BRUSH));
            let (left, top) = (area.x - bounds.x, area.y - bounds.y);
            Rectangle(dc, left, top, left + area.width, top + area.height);
            SelectObject(dc, old_brush);
            SelectObject(dc, old_pen);
        }
        EndPaint(window, &raw const paint);
    }
}

/// The part of the window the outline covers, its pen included; `None` before a drag.
fn outline_bounds(selecting: &Selecting) -> Option<Bounds> {
    let start = selecting.start?;
    let bounds = selecting.frozen.bounds;
    let area = Area::between(start, selecting.current, bounds);
    let (left, top) = (area.x - bounds.x, area.y - bounds.y);
    Some(
        Bounds::between((left, top), (left + area.width, top + area.height)).inflate(OUTLINE_WIDTH),
    )
}

/// Marks `area` of the window to be painted again, without erasing.
fn invalidate_area(window: HWND, area: Bounds) {
    let rect = RECT {
        left: area.left,
        top: area.top,
        right: area.right,
        bottom: area.bottom,
    };
    // SAFETY: plain call on our window; `rect` outlives it.
    unsafe { InvalidateRect(window, &raw const rect, 0) };
}

/// The frozen screen uploaded once into a bitmap compatible with the display, selected into its
/// own memory DC; both are deleted on drop.
struct ScreenBitmap {
    memory: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
}

impl ScreenBitmap {
    /// `None` when Windows has no memory for it (nothing is kept then).
    fn new(frozen: &Frozen) -> Option<Self> {
        let bounds = frozen.bounds;
        let info = bitmap_info(bounds.width, bounds.height);
        // SAFETY: the screen DC is released before returning; a DC or bitmap made here is either
        // owned by the result or deleted; the pixels match `info`.
        unsafe {
            let screen = GetDC(null_mut());
            let memory = CreateCompatibleDC(screen);
            let bitmap = CreateCompatibleBitmap(screen, bounds.width, bounds.height);
            ReleaseDC(null_mut(), screen);
            if memory.is_null() || bitmap.is_null() {
                if !bitmap.is_null() {
                    DeleteObject(bitmap);
                }
                if !memory.is_null() {
                    DeleteDC(memory);
                }
                return None;
            }
            let previous = SelectObject(memory, bitmap);
            SetDIBitsToDevice(
                memory,
                0,
                0,
                bounds.width as u32,
                bounds.height as u32,
                0,
                0,
                0,
                bounds.height as u32,
                frozen.bgra.as_ptr().cast(),
                &raw const info,
                DIB_RGB_COLORS,
            );
            Some(Self {
                memory,
                bitmap,
                previous,
            })
        }
    }
}

impl Drop for ScreenBitmap {
    fn drop(&mut self) {
        // SAFETY: ours; the bitmap is selected out before both are deleted, once.
        unsafe {
            SelectObject(self.memory, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.memory);
        }
    }
}

/// The outline's pen, deleted on drop (paints select it out again).
struct OutlinePen(HPEN);

impl OutlinePen {
    fn new() -> Self {
        // SAFETY: plain call; a null pen leaves the DC's own pen in place when selected.
        Self(unsafe { CreatePen(PS_SOLID, OUTLINE_WIDTH, OUTLINE_COLOR) })
    }
}

impl Drop for OutlinePen {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: ours, selected into no DC, deleted once.
            unsafe { DeleteObject(self.0) };
        }
    }
}
