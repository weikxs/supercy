use super::super::clipboard;
use super::super::consts::MB_ICONERROR;
use super::super::dialogs::local_time;
use super::super::dialogs::save_path;
use super::super::pins;
use super::super::system::held_keys;
use super::super::system::message;
use super::{
    COLOR_ID, COPY_ID, Editor, PIN_ID, REDO_ID, SAVE_ID, TOOL_ID, UNDO_ID, WIDTH_ID, invalidate,
    open,
};
use crate::annotate::Tool;
use crate::input::vk;
use crate::paste;
use crate::saving::screenshot_name;
use crate::text::wide;
use cy_ffi::AnnotationCommand;
use cy_ffi::ImageFormat;
use cy_ffi::PasteRepresentation;
use std::cell::RefCell;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW;

pub(super) const MB_YESNO: u32 = 0x4;

pub(super) const MB_ICONQUESTION: u32 = 0x20;

pub(super) const IDYES: i32 = 6;

/// The editor's keys; false for anything else.
pub(super) fn key(cell: &RefCell<Editor>, window: HWND, key: u32) -> bool {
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
        vk::DELETE | vk::BACK if !held.ctrl && !held.alt => {
            let Ok(mut editor) = cell.try_borrow_mut() else {
                return false;
            };
            let Some(id) = editor.selected.take() else {
                return false;
            };
            editor.change(AnnotationCommand::Delete { ids: vec![id] });
            invalidate(window);
            return true;
        }
        letter if !held.ctrl && !held.alt => {
            let Some(tool) = char::from_u32(letter).and_then(Tool::from_key) else {
                return false;
            };
            let Ok(mut editor) = cell.try_borrow_mut() else {
                return false;
            };
            editor.choose(tool);
            invalidate(window);
            return true;
        }
        _ => return false,
    };
    command(cell, window, id);
    true
}

/// A button or its key.
pub(super) fn command(cell: &RefCell<Editor>, window: HWND, id: usize) {
    if let Some(index) = id
        .checked_sub(TOOL_ID)
        .filter(|index| *index < Tool::ALL.len())
    {
        if let Ok(mut editor) = cell.try_borrow_mut() {
            editor.choose(Tool::ALL[index]);
        }
        invalidate(window);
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
pub(super) fn finish(cell: &RefCell<Editor>, window: HWND, pin: bool) {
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
pub(super) fn save(cell: &RefCell<Editor>, window: HWND) {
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
pub(super) fn close(cell: &RefCell<Editor>, window: HWND) {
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
