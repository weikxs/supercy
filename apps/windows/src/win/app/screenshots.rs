//! `supercy --screenshots <folder>`: renders the real windows — the history with demo items and
//! a pinyin search, the editor with demo shapes, a pin — into PNG files for the README, then
//! quits. None of the user's data is touched: the history lives in a temporary folder with an
//! in-memory key (no Credential Manager), nothing listens to or writes the clipboard, and no
//! shortcut or tray icon is registered. Each window draws itself into a bitmap (`PrintWindow`).
//! A windows-subsystem app has no console, so what happened is written to
//! `screenshots-windows.txt` beside the images; the exit code says whether all were made.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cy_ffi::{
    AnnotationDocument, CapturedImage, ExportImageFormat, ImageFormat, ImageOrigin, Language,
    SavedAnnotation, SupercyEngine,
};
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
    RDW_ALLCHILDREN, RDW_FRAME, RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow, ReleaseDC,
    SelectObject,
};
use windows_sys::Win32::Storage::Xps::PrintWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, DispatchMessageW, FindWindowW, GetWindowRect, MSG, PM_REMOVE, PeekMessageW,
    TranslateMessage,
};

use super::{fill_popup, wide_class};
use crate::demo;
use crate::history::History;
use crate::image::{self, Rgba};
use crate::keystore::MemoryKeystore;
use crate::snapshot::{self, Content, Format, cf};
use crate::strings::Strings;
use crate::text::{to_utf16le, wide};
use crate::win::capture::bitmap_info;
use crate::win::popup::Popup;
use crate::win::system::now_ms;
use crate::win::{editor, pins};

/// `PW_RENDERFULLCONTENT`: the window as the compositor shows it, child controls included.
const PW_RENDERFULLCONTENT: u32 = 2;
const DIB_RGB_COLORS: u32 = 0;
/// Time for a window to paint itself before it is drawn into the file.
const SETTLE: Duration = Duration::from_millis(800);
/// Where the history window opens.
const HISTORY_AT: POINT = POINT { x: 24, y: 24 };
/// Where the pin opens, and its longer side in pixels.
const PIN_AT: (i32, i32) = (40, 40);
const PIN_SIDE: u32 = 420;
/// Time between demo copies.
const COPY_GAP_MS: u64 = 90_000;
/// The report written beside the images.
const REPORT: &str = "screenshots-windows.txt";

/// Renders every screenshot into `folder`.
pub(super) fn run(folder: &Path) -> ExitCode {
    let mut report = String::new();
    let result = std::fs::create_dir_all(folder)
        .map_err(|error| error.to_string())
        .and_then(|()| render_all(folder, &mut report));
    if let Err(reason) = &result {
        let _ = writeln!(report, "failed: {reason}");
    }
    let _ = std::fs::write(folder.join(REPORT), &report);
    if result.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Keeps the demo history in a temporary folder, removed afterwards.
fn render_all(folder: &Path, report: &mut String) -> Result<(), String> {
    let data = std::env::temp_dir().join(format!("supercy-screenshots-{}", std::process::id()));
    std::fs::create_dir_all(&data).map_err(|error| error.to_string())?;
    let result = render_with(&data, folder, report);
    let _ = std::fs::remove_dir_all(&data);
    result
}

fn render_with(data: &Path, folder: &Path, report: &mut String) -> Result<(), String> {
    let engine = SupercyEngine::open(
        data.to_string_lossy().into_owned(),
        Arc::new(MemoryKeystore::default()),
        now_ms(),
    )
    .map_err(|error| error.to_string())?;
    let strings = Strings::for_language(Language::English, false);
    let picture = demo::picture(demo::PICTURE_WIDTH, demo::PICTURE_HEIGHT);
    fill_history(&engine, &picture)?;
    let mut written = history_shots(folder, &engine, strings)?;
    let (editor_shot, annotated) = editor_shot(folder, &engine, strings, &picture)?;
    written.push(editor_shot);
    written.push(pin_shot(folder, strings, &annotated)?);
    for path in written {
        let _ = writeln!(report, "wrote {}", path.display());
    }
    Ok(())
}

/// Copies the demo texts and the picture, as apps would, and pins one of them.
fn fill_history(engine: &SupercyEngine, picture: &Rgba) -> Result<(), String> {
    let mut at = now_ms();
    for (index, clip) in demo::CLIPS.iter().enumerate() {
        if index == demo::PICTURE_AFTER {
            at += COPY_GAP_MS;
            let shot = crate::capture::shot(picture).ok_or("the demo picture was not encoded")?;
            let image = CapturedImage {
                format: ImageFormat::Png,
                bytes: shot.png,
                width: shot.width,
                height: shot.height,
                thumbnail: shot.thumbnail,
                origin: ImageOrigin::Screenshot,
                annotation: None,
            };
            engine
                .ingest_image(image, at)
                .map_err(|error| error.to_string())?;
        }
        at += COPY_GAP_MS;
        let format = Format {
            id: cf::UNICODE_TEXT,
            name: None,
        };
        let text = Content::Data(to_utf16le(clip.text));
        let copied = snapshot::snapshot(vec![(format, text)], Some(clip.source()), at);
        engine.ingest(copied).map_err(|error| error.to_string())?;
    }
    let items = engine
        .list(None, 0, 100)
        .map_err(|error| error.to_string())?;
    let pinned = items
        .iter()
        .find(|item| item.preview == demo::PINNED)
        .ok_or("the demo item to pin is missing")?;
    engine
        .set_pinned(pinned.id.clone(), true, at)
        .map_err(|error| error.to_string())
}

/// The history window with the Chinese notes selected, then searched by pinyin initials.
fn history_shots(
    folder: &Path,
    engine: &Arc<SupercyEngine>,
    strings: &'static Strings,
) -> Result<Vec<PathBuf>, String> {
    let class = wide_class();
    // No app behind the window (its pointer is 0): its messages get the default handling.
    let popup = Popup::create(&class, 0, strings.app_name, strings.hints)
        .ok_or("the history window was not made")?;
    let mut history = History::new(Arc::clone(engine), strings.default_group);
    if let Some(row) = history
        .items()
        .iter()
        .position(|item| item.preview.starts_with(demo::SELECTED_PREFIX))
    {
        history.select(row);
    }
    popup.show_at(HISTORY_AT);
    fill_popup(&popup, &history, strings);
    let mut written = vec![save(folder, "windows-history.png", popup.window())?];
    history.set_query(demo::PINYIN_QUERY);
    popup.set_search(demo::PINYIN_QUERY);
    fill_popup(&popup, &history, strings);
    written.push(save(folder, "windows-history-search.png", popup.window())?);
    popup.hide();
    Ok(written)
}

/// The editor over the demo picture with the demo shapes; also returns the annotated image.
fn editor_shot(
    folder: &Path,
    engine: &Arc<SupercyEngine>,
    strings: &'static Strings,
    picture: &Rgba,
) -> Result<(PathBuf, Vec<u8>), String> {
    let png = image::encode_png(picture).ok_or("the demo picture was not encoded")?;
    let document =
        AnnotationDocument::from_png(png.clone(), 1.0).map_err(|error| error.to_string())?;
    editor::load_font(&document);
    for shape in demo::shapes() {
        document.apply(shape).map_err(|error| error.to_string())?;
    }
    let annotated = document
        .export(ExportImageFormat::Png)
        .map_err(|error| error.to_string())?;
    let saved = SavedAnnotation {
        base_png: png,
        scale: 1.0,
        document: document.save().map_err(|error| error.to_string())?,
    };
    if !editor::open_saved(saved, Arc::clone(engine), strings) {
        return Err("the editor did not open".to_owned());
    }
    let window = find(editor::CLASS).ok_or("the editor window is missing")?;
    let written = save(folder, "windows-editor.png", window);
    // SAFETY: our own editor window, destroyed once; it frees its state on WM_NCDESTROY.
    unsafe { DestroyWindow(window) };
    Ok((written?, annotated))
}

/// The annotated picture pinned to the screen, made smaller.
fn pin_shot(folder: &Path, strings: &'static Strings, annotated: &[u8]) -> Result<PathBuf, String> {
    let full = image::decode_png(annotated).ok_or("the annotated image was not decoded")?;
    let small = image::shrink(&full, PIN_SIDE);
    let png = image::encode_png(&small).ok_or("the pinned image was not encoded")?;
    if !pins::open(&small, png, Some(PIN_AT), strings) {
        return Err("the pin did not open".to_owned());
    }
    let window = find(pins::CLASS).ok_or("the pin window is missing")?;
    let written = save(folder, "windows-pin.png", window);
    // SAFETY: our own pin window, destroyed once; it frees its state on WM_NCDESTROY.
    unsafe { DestroyWindow(window) };
    written
}

/// Our top window of `class`.
fn find(class: &str) -> Option<HWND> {
    let class = wide(class);
    // SAFETY: `class` is NUL-terminated; a null title matches any.
    let window = unsafe { FindWindowW(class.as_ptr(), null()) };
    (!window.is_null()).then_some(window)
}

/// Lets `window` paint, draws it and writes it as `name` in `folder`.
fn save(folder: &Path, name: &str, window: HWND) -> Result<PathBuf, String> {
    settle(window);
    let image = capture(window).ok_or_else(|| format!("{name}: the window was not drawn"))?;
    let png = image::encode_png(&image).ok_or_else(|| format!("{name}: not encoded"))?;
    let path = folder.join(name);
    std::fs::write(&path, png).map_err(|error| format!("{name}: {error}"))?;
    Ok(path)
}

/// Repaints `window` and handles the messages for a moment, so every control has drawn.
fn settle(window: HWND) {
    // SAFETY: plain call on our window.
    unsafe {
        RedrawWindow(
            window,
            null(),
            null_mut(),
            RDW_INVALIDATE | RDW_UPDATENOW | RDW_ALLCHILDREN | RDW_FRAME,
        );
    }
    let until = Instant::now() + SETTLE;
    let mut msg = MSG::default();
    while Instant::now() < until {
        // SAFETY: `msg` is a valid out pointer; messages are dispatched as the app's loop does.
        unsafe {
            while PeekMessageW(&raw mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&raw const msg);
                DispatchMessageW(&raw const msg);
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// The window as shown, without the invisible resize borders around it.
fn capture(window: HWND) -> Option<Rgba> {
    let mut whole = RECT::default();
    // SAFETY: `whole` is a valid out pointer.
    if unsafe { GetWindowRect(window, &raw mut whole) } == 0 {
        return None;
    }
    let (width, height) = (whole.right - whole.left, whole.bottom - whole.top);
    if width <= 0 || height <= 0 {
        return None;
    }
    let bgra = print(window, width, height)?;
    let shown = frame_bounds(window).unwrap_or(whole);
    let left = (shown.left - whole.left).clamp(0, width);
    let top = (shown.top - whole.top).clamp(0, height);
    let right = (shown.right - whole.left).clamp(left, width);
    let bottom = (shown.bottom - whole.top).clamp(top, height);
    Some(demo::opaque_rgba(
        &bgra,
        width as u32,
        (left as u32, top as u32, right as u32, bottom as u32),
    ))
}

/// The visible bounds of a window with a frame (Windows 10 and later add invisible borders).
fn frame_bounds(window: HWND) -> Option<RECT> {
    let mut bounds = RECT::default();
    // SAFETY: `bounds` is a RECT, the size this attribute writes.
    let read = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&raw mut bounds).cast(),
            size_of::<RECT>() as u32,
        )
    } == 0;
    read.then_some(bounds)
}

/// The whole window drawn by itself into a top-down BGRA bitmap.
fn print(window: HWND, width: i32, height: i32) -> Option<Vec<u8>> {
    let mut bgra = vec![0u8; width as usize * height as usize * 4];
    let mut info = bitmap_info(width, height);
    // SAFETY: every GDI object made here is selected out and deleted before returning; `bgra`
    // holds the full top-down 32-bit image `info` describes.
    let drawn = unsafe {
        let screen = GetDC(null_mut());
        let memory = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let previous = SelectObject(memory, bitmap);
        let printed = PrintWindow(window, memory, PW_RENDERFULLCONTENT) != 0;
        SelectObject(memory, previous);
        let rows = GetDIBits(
            memory,
            bitmap,
            0,
            height as u32,
            bgra.as_mut_ptr().cast(),
            &raw mut info,
            DIB_RGB_COLORS,
        );
        DeleteObject(bitmap);
        DeleteDC(memory);
        ReleaseDC(null_mut(), screen);
        printed && rows == height
    };
    drawn.then_some(bgra)
}
