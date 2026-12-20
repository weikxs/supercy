//! The annotation editor: a window with a row of buttons over the image. A drag draws a shape
//! with the chosen tool (Shift: squares, circles, 45° lines); the core keeps the document and
//! renders the result after each edit, the window only shows it and outlines the shape under
//! way. Keys: the tool letters, Ctrl+Z / Ctrl+Y, Ctrl+C copy, Ctrl+S save, Alt+T pin, Esc.

use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::Arc;

use cy_ffi::{
    AnnotationCommand, AnnotationDocument, AnnotationPoint, AnnotationRect, CapturedImage,
    ExportImageFormat, ImageFormat, ImageOrigin, PasteRepresentation, SupercyEngine,
};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreatePen, CreateSolidBrush,
    DeleteDC, DeleteObject, Ellipse, EndPaint, FillRect, GetStockObject, InvalidateRect, LineTo,
    MoveToEx, PAINTSTRUCT, Polyline, Rectangle, SelectObject, SetStretchBltMode, StretchDIBits,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetWindowLongPtrW, LoadCursorW,
    MessageBoxW, MoveWindow, RegisterClassExW, SendMessageW, SetForegroundWindow,
    SetWindowLongPtrW, ShowWindow, WNDCLASSEXW,
};

use super::capture::bitmap_info;
use super::clipboard;
use super::consts::{
    GWLP_USERDATA, IDC_ARROW, MB_ICONERROR, SW_SHOW, WM_CLOSE, WM_COMMAND, WM_KEYDOWN,
    WM_LBUTTONUP, WM_SETFONT, WM_SYSKEYDOWN, WS_CHILD, WS_VISIBLE,
};
use super::dialogs::{local_time, save_path};
use super::pins;
use super::system::{cursor, held_keys, instance, message, now_ms, work_area};
use crate::annotate::{Palette, Tool, View, click_shape, drag_shape, stroke_shape};
use crate::image::{self, Rgba};
use crate::input::vk;
use crate::paste;
use crate::saving::screenshot_name;
use crate::strings::Strings;
use crate::text::wide;

const CLASS: &str = "SupercyEditor";
const WM_PAINT: u32 = 0x000F;
const WM_SIZE: u32 = 0x0005;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_NCDESTROY: u32 = 0x0082;
const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
const BS_PUSHBUTTON: u32 = 0;
const BS_AUTORADIOBUTTON: u32 = 0x9;
const BS_PUSHLIKE: u32 = 0x1000;
const BM_SETCHECK: u32 = 0x00F1;
const MB_YESNO: u32 = 0x4;
const MB_ICONQUESTION: u32 = 0x20;
const IDYES: i32 = 6;
const SRCCOPY: u32 = 0x00CC_0020;
const HALFTONE: i32 = 4;
const DIB_RGB_COLORS: u32 = 0;
const PS_SOLID: i32 = 0;
const NULL_BRUSH: i32 = 5;
const DEFAULT_GUI_FONT: i32 = 17;
/// The window's background (COLORREF 0x00BBGGRR).
const BACKGROUND: u32 = 0x00F3_F3F3;
/// Sizes at 100 %, scaled to the window's DPI.
const TOOLBAR: i32 = 40;
const BUTTON_WIDTH: i32 = 76;
const BUTTON_HEIGHT: i32 = 28;
const GAP: i32 = 4;
const SWATCH: i32 = 22;
const BASE_DPI: i32 = 96;
/// Button ids: the tools first, then the other buttons.
const TOOL_ID: usize = 100;
const COLOR_ID: usize = 200;
const WIDTH_ID: usize = 201;
const UNDO_ID: usize = 202;
const REDO_ID: usize = 203;
const COPY_ID: usize = 204;
const SAVE_ID: usize = 205;
const PIN_ID: usize = 206;

/// A drag under way on the image.
struct Drag {
    start: AnnotationPoint,
    current: AnnotationPoint,
    points: Vec<AnnotationPoint>,
}

/// One open editor.
struct Editor {
    document: Arc<AnnotationDocument>,
    /// The rendered document, top-down BGRA.
    composite: Vec<u8>,
    width: u32,
    height: u32,
    tool: Tool,
    palette: Palette,
    drag: Option<Drag>,
    /// Edits not yet copied, saved or pinned.
    edited: bool,
    tool_buttons: Vec<HWND>,
    other_buttons: Vec<HWND>,
    engine: Arc<SupercyEngine>,
    strings: &'static Strings,
}

/// Opens an editor on `png`; false when the image cannot be read (the caller says so).
pub fn open(png: Vec<u8>, engine: Arc<SupercyEngine>, strings: &'static Strings) -> bool {
    let Ok(document) = AnnotationDocument::from_png(png, 1.0) else {
        return false;
    };
    let (width, height) = (document.image_width(), document.image_height());
    let mut editor = Editor {
        document,
        composite: Vec::new(),
        width,
        height,
        tool: Tool::Rect,
        palette: Palette::new(),
        drag: None,
        edited: false,
        tool_buttons: Vec::new(),
        other_buttons: Vec::new(),
        engine,
        strings,
    };
    editor.render();
    let class = register();
    let title = wide(strings.editor_title);
    let area = work_area(cursor());
    let (screen_width, screen_height) = (area.right - area.left, area.bottom - area.top);
    let window_width =
        (i32::try_from(width).unwrap_or(i32::MAX) + 40).clamp(720, screen_width * 9 / 10);
    let window_height =
        (i32::try_from(height).unwrap_or(i32::MAX) + 120).clamp(480, screen_height * 9 / 10);
    // SAFETY: the class is registered; the editor's box is handed to the window, which frees it
    // on WM_NCDESTROY.
    unsafe {
        let window = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            area.left + (screen_width - window_width) / 2,
            area.top + (screen_height - window_height) / 2,
            window_width,
            window_height,
            null_mut(),
            null_mut(),
            instance(),
            null(),
        );
        if window.is_null() {
            return false;
        }
        make_buttons(&mut editor, window);
        let cell = Box::new(RefCell::new(editor));
        SetWindowLongPtrW(window, GWLP_USERDATA, Box::into_raw(cell) as isize);
        ShowWindow(window, SW_SHOW);
        SetForegroundWindow(window);
        SetFocus(window);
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

/// The buttons: one per tool (the chosen one stays pressed), then colour, width, undo, redo,
/// copy, save and pin. They are placed by `layout`.
fn make_buttons(editor: &mut Editor, window: HWND) {
    let button = wide("BUTTON");
    let make = |label: &str, id: usize, style: u32| {
        let text = wide(label);
        // SAFETY: `button` and `text` are NUL-terminated; a child's menu argument is its id.
        let control = unsafe {
            CreateWindowExW(
                0,
                button.as_ptr(),
                text.as_ptr(),
                WS_CHILD | WS_VISIBLE | style,
                0,
                0,
                0,
                0,
                window,
                id as *mut core::ffi::c_void,
                instance(),
                null(),
            )
        };
        // SAFETY: the stock font outlives every window.
        unsafe {
            SendMessageW(
                control,
                WM_SETFONT,
                GetStockObject(DEFAULT_GUI_FONT) as usize,
                1,
            )
        };
        control
    };
    let strings = editor.strings;
    editor.tool_buttons = Tool::ALL
        .iter()
        .zip(strings.tools)
        .enumerate()
        .map(|(index, (tool, name))| {
            let label = format!("{name} ({})", tool.key().to_ascii_uppercase());
            make(&label, TOOL_ID + index, BS_AUTORADIOBUTTON | BS_PUSHLIKE)
        })
        .collect();
    editor.other_buttons = [
        (strings.color, COLOR_ID),
        (strings.width, WIDTH_ID),
        (strings.undo, UNDO_ID),
        (strings.redo, REDO_ID),
        (strings.copy, COPY_ID),
        (strings.save_as, SAVE_ID),
        (strings.pin_to_screen, PIN_ID),
    ]
    .into_iter()
    .map(|(label, id)| make(label, id, BS_PUSHBUTTON))
    .collect();
    show_tool(editor);
}

/// Presses the chosen tool's button and releases the others.
fn show_tool(editor: &Editor) {
    for (button, tool) in editor.tool_buttons.iter().zip(Tool::ALL) {
        // SAFETY: our own buttons.
        unsafe { SendMessageW(*button, BM_SETCHECK, usize::from(tool == editor.tool), 0) };
    }
}

/// Places the buttons in rows across the top, at the window's DPI.
fn layout(editor: &Editor, window: HWND) {
    let scale = |size: i32| size * dpi(window) / BASE_DPI;
    let client = client_rect(window);
    let (mut x, mut y) = (scale(GAP), scale(GAP));
    let right = client.right - swatch_room(window);
    for button in editor.tool_buttons.iter().chain(&editor.other_buttons) {
        if x + scale(BUTTON_WIDTH) > right && x > scale(GAP) {
            x = scale(GAP);
            y += scale(BUTTON_HEIGHT) + scale(GAP);
        }
        // SAFETY: our own button.
        unsafe { MoveWindow(*button, x, y, scale(BUTTON_WIDTH), scale(BUTTON_HEIGHT), 1) };
        x += scale(BUTTON_WIDTH) + scale(GAP);
    }
}

/// Width kept free at the right of the button rows for the colour swatch.
fn swatch_room(window: HWND) -> i32 {
    (SWATCH + GAP * 3) * dpi(window) / BASE_DPI
}

fn dpi(window: HWND) -> i32 {
    // SAFETY: plain call; 0 when Windows cannot tell.
    let reported = unsafe { GetDpiForWindow(window) } as i32;
    if reported > 0 { reported } else { BASE_DPI }
}

fn client_rect(window: HWND) -> RECT {
    let mut client = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: valid out pointer.
    unsafe { GetClientRect(window, &raw mut client) };
    client
}

/// The height the button rows take, from the last button's bottom edge.
fn toolbar_height(editor: &Editor, window: HWND) -> i32 {
    let rows = editor
        .tool_buttons
        .len()
        .saturating_add(editor.other_buttons.len());
    let scale = |size: i32| size * dpi(window) / BASE_DPI;
    let usable = client_rect(window).right - swatch_room(window) - scale(GAP);
    let per_row = (usable / (scale(BUTTON_WIDTH) + scale(GAP))).max(1);
    let count = i32::try_from(rows).unwrap_or(i32::MAX);
    let row_count = (count + per_row - 1) / per_row;
    (row_count * (scale(BUTTON_HEIGHT) + scale(GAP)) + scale(GAP)).max(scale(TOOLBAR))
}

/// Where the image sits below the buttons.
fn view(editor: &Editor, window: HWND) -> View {
    let client = client_rect(window);
    let top = toolbar_height(editor, window);
    View::fit(
        (editor.width, editor.height),
        (0, top, client.right, client.bottom - top),
    )
}

impl Editor {
    /// Renders the document into `composite`.
    fn render(&mut self) {
        let whole = AnnotationRect {
            x: 0.0,
            y: 0.0,
            width: self.width as f32,
            height: self.height as f32,
        };
        if let Ok(region) = self.document.render_region(whole) {
            self.composite = region
                .rgba
                .chunks_exact(4)
                .flat_map(|pixel| [pixel[2], pixel[1], pixel[0], pixel[3]])
                .collect();
        }
    }

    /// Adds the shape the finished gesture made, if any.
    fn finish_drag(&mut self, constrain: bool) {
        let Some(drag) = self.drag.take() else { return };
        let strength = self.palette.width();
        let kind = if self.tool.is_stroke() {
            stroke_shape(self.tool, &drag.points)
        } else {
            drag_shape(self.tool, drag.start, drag.current, constrain, strength)
                .or_else(|| click_shape(self.tool, drag.start))
        };
        let Some(kind) = kind else { return };
        let command = AnnotationCommand::Add {
            kind,
            style: self.palette.style(),
        };
        if self.document.apply(command).is_ok() {
            self.edited = true;
            self.render();
        }
    }

    /// The finished image as PNG, with its pixels.
    fn exported(&self) -> Option<(Vec<u8>, Rgba)> {
        let png = self.document.export(ExportImageFormat::Png).ok()?;
        let pixels = image::decode_png(&png)?;
        Some((png, pixels))
    }

    /// Keeps the finished image in the history as an edited image.
    fn record(&self, png: Vec<u8>, pixels: &Rgba) {
        let thumbnail = image::encode_png(&image::shrink(pixels, image::THUMBNAIL_PIXELS));
        let edited = CapturedImage {
            format: ImageFormat::Png,
            bytes: png,
            width: pixels.width,
            height: pixels.height,
            thumbnail,
            origin: ImageOrigin::Edited,
        };
        let _ = self.engine.ingest_image(edited, now_ms());
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: the pointer is 0 or this window's own editor, freed only on WM_NCDESTROY below.
    let cell =
        unsafe { (GetWindowLongPtrW(window, GWLP_USERDATA) as *const RefCell<Editor>).as_ref() };
    if let Some(cell) = cell
        && let Some(result) = handle(cell, window, message, wparam, lparam)
    {
        return result;
    }
    // SAFETY: the default handling of a message for our window.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

fn handle(
    cell: &RefCell<Editor>,
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    match message {
        WM_NCDESTROY => {
            // SAFETY: the box made in `open`, freed once; the pointer is cleared first.
            unsafe {
                let raw = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut RefCell<Editor>;
                SetWindowLongPtrW(window, GWLP_USERDATA, 0);
                drop(Box::from_raw(raw));
            }
            None
        }
        WM_SIZE => {
            let editor = cell.try_borrow().ok()?;
            layout(&editor, window);
            invalidate(window);
            None
        }
        WM_ERASEBKGND => Some(1),
        WM_PAINT => {
            let editor = cell.try_borrow().ok()?;
            paint(&editor, window);
            Some(0)
        }
        WM_LBUTTONDOWN => {
            let mut editor = cell.try_borrow_mut().ok()?;
            let point = view(&editor, window).to_image(low(lparam), high(lparam));
            if point.y < 0.0 {
                return None;
            }
            editor.drag = Some(Drag {
                start: point,
                current: point,
                points: vec![point],
            });
            // SAFETY: plain calls on our window.
            unsafe {
                SetCapture(window);
                SetFocus(window);
            }
            Some(0)
        }
        WM_MOUSEMOVE => {
            let mut editor = cell.try_borrow_mut().ok()?;
            let point = view(&editor, window).to_image(low(lparam), high(lparam));
            let drag = editor.drag.as_mut()?;
            drag.current = point;
            drag.points.push(point);
            invalidate(window);
            Some(0)
        }
        WM_LBUTTONUP => {
            // SAFETY: plain call.
            unsafe { ReleaseCapture() };
            cell.try_borrow_mut().ok()?.finish_drag(held_keys().shift);
            invalidate(window);
            Some(0)
        }
        WM_COMMAND => {
            command(cell, window, wparam & 0xFFFF);
            // The buttons took the keyboard: give it back to the editor for the tool keys.
            // SAFETY: plain call on our window.
            unsafe { SetFocus(window) };
            Some(0)
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => key(cell, window, wparam as u32).then_some(0),
        WM_CLOSE => {
            close(cell, window);
            Some(0)
        }
        _ => None,
    }
}

fn low(lparam: LPARAM) -> i32 {
    i32::from((lparam & 0xFFFF) as u16 as i16)
}

fn high(lparam: LPARAM) -> i32 {
    i32::from(((lparam >> 16) & 0xFFFF) as u16 as i16)
}

fn invalidate(window: HWND) {
    // SAFETY: plain call on our window.
    unsafe { InvalidateRect(window, null(), 0) };
}

/// The editor's keys; false for anything else.
fn key(cell: &RefCell<Editor>, window: HWND, key: u32) -> bool {
    let held = held_keys();
    let id = match key {
        vk::ESCAPE => {
            close(cell, window);
            return true;
        }
        0x5A if held.ctrl && held.shift => REDO_ID,
        0x5A if held.ctrl => UNDO_ID,
        0x59 if held.ctrl => REDO_ID,
        0x43 if held.ctrl => COPY_ID,
        0x53 if held.ctrl => SAVE_ID,
        vk::T if held.alt => PIN_ID,
        letter if !held.ctrl && !held.alt => {
            let Some(tool) = char::from_u32(letter).and_then(Tool::from_key) else {
                return false;
            };
            let Ok(mut editor) = cell.try_borrow_mut() else {
                return false;
            };
            editor.tool = tool;
            show_tool(&editor);
            return true;
        }
        _ => return false,
    };
    command(cell, window, id);
    true
}

/// A button or its key.
fn command(cell: &RefCell<Editor>, window: HWND, id: usize) {
    if let Some(index) = id
        .checked_sub(TOOL_ID)
        .filter(|index| *index < Tool::ALL.len())
    {
        if let Ok(mut editor) = cell.try_borrow_mut() {
            editor.tool = Tool::ALL[index];
            show_tool(&editor);
        }
        return;
    }
    match id {
        COLOR_ID | WIDTH_ID | UNDO_ID | REDO_ID => {
            let Ok(mut editor) = cell.try_borrow_mut() else {
                return;
            };
            match id {
                COLOR_ID => editor.palette = editor.palette.next_color(),
                WIDTH_ID => editor.palette = editor.palette.next_width(),
                UNDO_ID if editor.document.undo() => editor.render(),
                REDO_ID if editor.document.redo() => editor.render(),
                _ => {}
            }
            invalidate(window);
        }
        COPY_ID | PIN_ID => finish(cell, window, id == PIN_ID),
        SAVE_ID => save(cell, window),
        _ => {}
    }
}

/// Copy (the history records the copy) or pin (recorded as an edited image), then close.
fn finish(cell: &RefCell<Editor>, window: HWND, pin: bool) {
    let Some((png, pixels, strings)) = cell.try_borrow_mut().ok().and_then(|mut editor| {
        let (png, pixels) = editor.exported()?;
        editor.edited = false;
        if pin {
            editor.record(png.clone(), &pixels);
        }
        Some((png, pixels, editor.strings))
    }) else {
        return;
    };
    if pin {
        pins::open(&pixels, png, None, strings);
    } else {
        let picture = PasteRepresentation::Image {
            format: ImageFormat::Png,
            width: pixels.width,
            height: pixels.height,
            bytes: png,
        };
        clipboard::write(window, &paste::outputs(&[picture], false));
    }
    // SAFETY: our own window; nothing holds the editor now.
    unsafe { DestroyWindow(window) };
}

/// Asks where to save the finished image and writes it there; it is kept in the history too.
fn save(cell: &RefCell<Editor>, window: HWND) {
    let Some((png, pixels, strings)) = cell.try_borrow().ok().and_then(|editor| {
        editor
            .exported()
            .map(|(png, pixels)| (png, pixels, editor.strings))
    }) else {
        return;
    };
    // The dialog runs its own message loop: the editor is not held meanwhile.
    let name = screenshot_name(local_time());
    let Some(path) = save_path(window, &name, strings.png_image, "*.png", "png") else {
        return;
    };
    match std::fs::write(&path, &png) {
        Ok(()) => {
            if let Ok(mut editor) = cell.try_borrow_mut() {
                editor.edited = false;
                editor.record(png, &pixels);
            }
        }
        Err(error) => message(
            strings.app_name,
            &format!("{}\n\n{error}", strings.save_failed),
            MB_ICONERROR,
        ),
    }
}

/// Closes the editor, asking first when there are edits not copied, saved or pinned.
fn close(cell: &RefCell<Editor>, window: HWND) {
    let Some((edited, strings)) = cell
        .try_borrow()
        .ok()
        .map(|editor| (editor.edited, editor.strings))
    else {
        return;
    };
    if edited {
        let (title, text) = (wide(strings.editor_title), wide(strings.discard_changes));
        // SAFETY: both strings are NUL-terminated; the box is owned by our window.
        let answer = unsafe {
            MessageBoxW(
                window,
                text.as_ptr(),
                title.as_ptr(),
                MB_YESNO | MB_ICONQUESTION,
            )
        };
        if answer != IDYES {
            return;
        }
    }
    // SAFETY: our own window.
    unsafe { DestroyWindow(window) };
}

/// Draws the background, the image, the shape under way and the colour swatch, through a
/// bitmap so nothing flickers.
fn paint(editor: &Editor, window: HWND) {
    let client = client_rect(window);
    let view = view(editor, window);
    let mut paint = PAINTSTRUCT::default();
    let info = bitmap_info(editor.width as i32, editor.height as i32);
    // SAFETY: drawing into a memory bitmap of the client's size, copied to the window between
    // BeginPaint and EndPaint; every GDI object made here is selected out and deleted.
    unsafe {
        let dc = BeginPaint(window, &raw mut paint);
        let memory = CreateCompatibleDC(dc);
        let bitmap = CreateCompatibleBitmap(dc, client.right.max(1), client.bottom.max(1));
        let previous_bitmap = SelectObject(memory, bitmap);
        let background = CreateSolidBrush(BACKGROUND);
        FillRect(memory, &raw const client, background);
        DeleteObject(background);
        if !editor.composite.is_empty() {
            let (right, bottom) = view.to_window(AnnotationPoint {
                x: editor.width as f32,
                y: editor.height as f32,
            });
            SetStretchBltMode(memory, HALFTONE);
            StretchDIBits(
                memory,
                view.left,
                view.top,
                right - view.left,
                bottom - view.top,
                0,
                0,
                editor.width as i32,
                editor.height as i32,
                editor.composite.as_ptr().cast(),
                &raw const info,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
        }
        draw_gesture(editor, memory, view);
        draw_swatch(editor, memory, window);
        BitBlt(dc, 0, 0, client.right, client.bottom, memory, 0, 0, SRCCOPY);
        SelectObject(memory, previous_bitmap);
        DeleteObject(bitmap);
        DeleteDC(memory);
        EndPaint(window, &raw const paint);
    }
}

/// Outlines the shape under way in the chosen colour (the core renders it once it is added).
fn draw_gesture(editor: &Editor, dc: windows_sys::Win32::Graphics::Gdi::HDC, view: View) {
    let Some(drag) = &editor.drag else { return };
    let color = editor.palette.color();
    let colorref = u32::from(color.r) | (u32::from(color.g) << 8) | (u32::from(color.b) << 16);
    let width = ((editor.palette.width() * view.scale).round() as i32).max(1);
    let (x0, y0) = view.to_window(drag.start);
    let (x1, y1) = view.to_window(drag.current);
    // SAFETY: the pen and brush are selected out and the pen deleted before returning.
    unsafe {
        let pen = CreatePen(PS_SOLID, width, colorref);
        let old_pen = SelectObject(dc, pen);
        let old_brush = SelectObject(dc, GetStockObject(NULL_BRUSH));
        match editor.tool {
            Tool::Rect | Tool::Mosaic | Tool::Blur => {
                Rectangle(dc, x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1));
            }
            Tool::Ellipse => {
                Ellipse(dc, x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1));
            }
            Tool::Line | Tool::Arrow => {
                MoveToEx(dc, x0, y0, null_mut());
                LineTo(dc, x1, y1);
            }
            Tool::Pen | Tool::Highlighter => {
                let points: Vec<POINT> = drag
                    .points
                    .iter()
                    .map(|point| {
                        let (x, y) = view.to_window(*point);
                        POINT { x, y }
                    })
                    .collect();
                Polyline(
                    dc,
                    points.as_ptr(),
                    i32::try_from(points.len()).unwrap_or(i32::MAX),
                );
            }
            Tool::Step => {}
        }
        SelectObject(dc, old_brush);
        SelectObject(dc, old_pen);
        DeleteObject(pen);
    }
}

/// A square of the chosen colour, with a border as thick as the chosen width, at the right end
/// of the button rows.
fn draw_swatch(editor: &Editor, dc: windows_sys::Win32::Graphics::Gdi::HDC, window: HWND) {
    let scale = |size: i32| size * dpi(window) / BASE_DPI;
    let client = client_rect(window);
    let color = editor.palette.color();
    let colorref = u32::from(color.r) | (u32::from(color.g) << 8) | (u32::from(color.b) << 16);
    let side = scale(SWATCH);
    let left = client.right - side - scale(GAP) * 2;
    let top = scale(GAP) + (scale(BUTTON_HEIGHT) - side) / 2;
    let square = RECT {
        left,
        top,
        right: left + side,
        bottom: top + side,
    };
    // SAFETY: the brush is deleted after use.
    unsafe {
        let brush = CreateSolidBrush(colorref);
        FillRect(dc, &raw const square, brush);
        DeleteObject(brush);
    }
}
