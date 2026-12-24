//! The annotation editor: a window with a row of buttons over the image. A drag draws a shape
//! with the chosen tool (Shift: squares, circles, 45° lines); the core keeps the document and
//! renders the result after each edit, the window only shows it and outlines the shape under
//! way. The select tool moves a shape (Delete removes it), the text tool opens a box to type in
//! (Ctrl+Enter keeps the text, Esc drops it), the eraser deletes what it passes over and the crop
//! tool keeps the part dragged out. Keys: the tool letters, Ctrl+Z / Ctrl+Y, Ctrl+C copy, Ctrl+S
//! save, Alt+T pin, Esc.
//!
//! `draw` paints the window over the bitmaps `frame` keeps, `text` runs the text box, `actions`
//! handles the buttons and keys.

mod actions;
mod draw;
mod frame;
mod text;

use super::consts::GWLP_USERDATA;
use super::consts::IDC_ARROW;
use super::consts::SW_SHOW;
use super::consts::WM_CLOSE;
use super::consts::WM_COMMAND;
use super::consts::WM_KEYDOWN;
use super::consts::WM_LBUTTONUP;
use super::consts::WM_SETFONT;
use super::consts::WM_SYSKEYDOWN;
use super::consts::WM_TEXT_DONE;
use super::consts::WS_CHILD;
use super::consts::WS_VISIBLE;
use super::system::cursor;
use super::system::held_keys;
use super::system::instance;
use super::system::now_ms;
use super::system::work_area;
use crate::annotate::ERASER_RADIUS;
use crate::annotate::FONT_CANDIDATES;
use crate::annotate::Palette;
use crate::annotate::Tool;
use crate::annotate::View;
use crate::annotate::click_shape;
use crate::annotate::crop_box;
use crate::annotate::drag_shape;
use crate::annotate::stroke_shape;
use crate::image;
use crate::image::Rgba;
use crate::repaint::{Bounds, changed, rgba_to_bgra};
use crate::strings::Strings;
use crate::text::wide;
use actions::{close, command, key};
use cy_ffi::AnnotationCommand;
use cy_ffi::AnnotationDocument;
use cy_ffi::AnnotationPoint;
use cy_ffi::AnnotationRect;
use cy_ffi::CapturedImage;
use cy_ffi::ExportImageFormat;
use cy_ffi::ImageFormat;
use cy_ffi::ImageOrigin;
use cy_ffi::SavedAnnotation;
use cy_ffi::SupercyEngine;
use draw::{gesture_bounds, paint};
use frame::Frame;
use std::cell::RefCell;
use std::ptr::null;
use std::ptr::null_mut;
use std::sync::Arc;
use text::{TEXT_KEEP, commit_text, drop_text, open_text_box};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::LPARAM;
use windows_sys::Win32::Foundation::LRESULT;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Foundation::WPARAM;
use windows_sys::Win32::Graphics::Gdi::GetStockObject;
use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetCapture;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::CreateWindowExW;
use windows_sys::Win32::UI::WindowsAndMessaging::DefWindowProcW;
use windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW;
use windows_sys::Win32::UI::WindowsAndMessaging::LoadCursorW;
use windows_sys::Win32::UI::WindowsAndMessaging::MoveWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::RegisterClassExW;
use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;
use windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW;
use windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::WNDCLASSEXW;

/// The editor window's class, by which the screenshot run finds it.
pub(crate) const CLASS: &str = "SupercyEditor";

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

const DEFAULT_GUI_FONT: i32 = 17;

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

/// Text being typed: an edit control over the image, and where its first line starts.
struct TextBox {
    control: HWND,
    origin: AnnotationPoint,
}

/// One open editor.
struct Editor {
    document: Arc<AnnotationDocument>,
    /// The image under the shapes and its pixels per pixel of the screen, kept with every result
    /// so the shapes can be changed again later (FR-11.15).
    base_png: Vec<u8>,
    scale: f32,
    /// The rendered document, top-down BGRA.
    composite: Vec<u8>,
    /// Counts the renders, so the cached frame knows when `composite` changed.
    generation: u64,
    /// The background and the scaled image, kept between paints.
    frame: RefCell<Option<Frame>>,
    width: u32,
    height: u32,
    tool: Tool,
    palette: Palette,
    drag: Option<Drag>,
    /// The shape chosen with the select tool.
    selected: Option<u64>,
    /// The text being typed with the text tool.
    text_box: Option<TextBox>,
    /// Edits not yet copied, saved or pinned.
    edited: bool,
    tool_buttons: Vec<HWND>,
    other_buttons: Vec<HWND>,
    engine: Arc<SupercyEngine>,
    strings: &'static Strings,
}

/// Opens an editor on `png`; false when the image cannot be read (the caller says so).
pub fn open(png: Vec<u8>, engine: Arc<SupercyEngine>, strings: &'static Strings) -> bool {
    let Ok(document) = AnnotationDocument::from_png(png.clone(), 1.0) else {
        return false;
    };
    show(document, png, 1.0, engine, strings)
}

/// Opens an image made in the editor with its shapes, to change them again; false when it
/// cannot be read.
pub fn open_saved(
    saved: SavedAnnotation,
    engine: Arc<SupercyEngine>,
    strings: &'static Strings,
) -> bool {
    let SavedAnnotation {
        base_png,
        scale,
        document,
    } = saved;
    let Ok(document) = AnnotationDocument::from_saved(base_png.clone(), scale, document) else {
        return false;
    };
    show(document, base_png, scale, engine, strings)
}

fn show(
    document: Arc<AnnotationDocument>,
    base_png: Vec<u8>,
    scale: f32,
    engine: Arc<SupercyEngine>,
    strings: &'static Strings,
) -> bool {
    let (width, height) = (document.image_width(), document.image_height());
    let mut editor = Editor {
        document,
        base_png,
        scale,
        composite: Vec::new(),
        generation: 0,
        frame: RefCell::new(None),
        width,
        height,
        tool: Tool::Rect,
        palette: Palette::new(),
        drag: None,
        selected: None,
        text_box: None,
        edited: false,
        tool_buttons: Vec::new(),
        other_buttons: Vec::new(),
        engine,
        strings,
    };
    load_font(&editor.document);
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

/// Hands the core a Windows font that covers Chinese and Latin text, for text and step numbers.
pub(crate) fn load_font(document: &AnnotationDocument) {
    let Some(windows) = std::env::var_os("WINDIR") else {
        return;
    };
    let fonts = std::path::Path::new(&windows).join("Fonts");
    for (file, index) in FONT_CANDIDATES {
        if let Ok(bytes) = std::fs::read(fonts.join(file))
            && document.set_font(Some(bytes), index).is_ok()
        {
            return;
        }
    }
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
            // The core's pixels are reordered where they are, not copied.
            let mut pixels = region.rgba;
            rgba_to_bgra(&mut pixels);
            self.composite = pixels;
            self.generation = self.generation.wrapping_add(1);
        }
    }

    /// Adds the shape the finished gesture made, if any.
    fn finish_drag(&mut self, constrain: bool) {
        let Some(drag) = self.drag.take() else { return };
        let strength = self.palette.width();
        let edit = match self.tool {
            Tool::Select => self.selected.and_then(|id| {
                let (dx, dy) = (drag.current.x - drag.start.x, drag.current.y - drag.start.y);
                (dx.abs() >= 1.0 || dy.abs() >= 1.0).then_some(AnnotationCommand::Move {
                    ids: vec![id],
                    dx,
                    dy,
                })
            }),
            Tool::Eraser => Some(AnnotationCommand::Erase {
                path: drag.points.clone(),
                radius: ERASER_RADIUS,
            }),
            Tool::Crop => crop_box(drag.start, drag.current, self.width, self.height)
                .map(|rect| AnnotationCommand::Crop { rect: Some(rect) }),
            _ => None,
        };
        if let Some(command) = edit {
            self.change(command);
            return;
        }
        let kind = if self.tool.is_stroke() {
            stroke_shape(self.tool, &drag.points)
        } else {
            drag_shape(self.tool, drag.start, drag.current, constrain, strength)
                .or_else(|| click_shape(self.tool, drag.start))
        };
        let Some(kind) = kind else { return };
        let style = self.palette.style();
        self.change(AnnotationCommand::Add { kind, style });
    }

    /// Applies one edit and renders the result.
    fn change(&mut self, command: AnnotationCommand) {
        if self.document.apply(command).is_ok() {
            self.edited = true;
            self.render();
        }
    }

    /// Chooses a tool: the text being typed is kept, and the selection goes with the select tool.
    fn choose(&mut self, tool: Tool) {
        if tool != Tool::Select {
            self.selected = None;
        }
        self.tool = tool;
        show_tool(self);
    }

    /// The finished image as PNG, with its pixels.
    fn exported(&self) -> Option<(Vec<u8>, Rgba)> {
        let png = self.document.export(ExportImageFormat::Png).ok()?;
        let pixels = image::decode_png(&png)?;
        Some((png, pixels))
    }

    /// The base image and the shapes as they are now; nothing when the document cannot be saved,
    /// and the result is then kept as an image only.
    fn saved_source(&self) -> Option<SavedAnnotation> {
        let document = self.document.save().ok()?;
        Some(SavedAnnotation {
            base_png: self.base_png.clone(),
            scale: self.scale,
            document,
        })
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
            annotation: self.saved_source(),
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
            // A click elsewhere ends the text being typed.
            commit_text(cell, window);
            let mut editor = cell.try_borrow_mut().ok()?;
            let point = view(&editor, window).to_image(low(lparam), high(lparam));
            if point.y < 0.0 {
                return None;
            }
            match editor.tool {
                Tool::Text => {
                    open_text_box(&mut editor, window, (low(lparam), high(lparam)), point);
                    return Some(0);
                }
                Tool::Select => editor.selected = editor.document.hit_test(point),
                _ => {}
            }
            invalidate(window);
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
            let view = view(&editor, window);
            let point = view.to_image(low(lparam), high(lparam));
            let before = gesture_bounds(&editor, view);
            let drag = editor.drag.as_mut()?;
            drag.current = point;
            drag.points.push(point);
            // Only where the outline was and where it is now is drawn again.
            if let Some(area) = changed(before, gesture_bounds(&editor, view)) {
                invalidate_area(window, area);
            }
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
        WM_TEXT_DONE => {
            if wparam == TEXT_KEEP {
                commit_text(cell, window);
            } else {
                drop_text(cell);
            }
            invalidate(window);
            Some(0)
        }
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
