//! The editor's buttons and keys, the text box, and finishing: copy or pin (both kept in the
//! history as an edited image with its shapes, then the editor closes), save, or close after
//! asking when there are edits not kept.

use std::rc::Rc;

use cy_ffi::{
    AnnotationCommand, AnnotationPoint, AnnotationShapeKind, ImageOrigin, SavedAnnotation,
};
use gtk4 as gtk;
use gtk4::glib::translate::IntoGlib;
use gtk4::prelude::*;
use gtk4::{gdk, glib};

use super::{Editor, GAP, TextBox};
use crate::annotate::keys::{EditorKey, editor_key};
use crate::annotate::{TEXT_SIZE, Tool};
use crate::image::Rgba;
use crate::x11::shots::{copy_png, held, keep_while_open, pins, saving};
use crate::x11::{dialogs, hooks};

/// The text box's size, in logical pixels (as on Windows).
const TEXT_BOX: (i32, i32) = (260, 72);

/// The row of buttons: one per tool (the chosen one stays pressed), then colour, width, undo,
/// redo, copy, save and pin, and the colour swatch.
pub(super) fn toolbar(editor: &Rc<Editor>) -> gtk::FlowBox {
    let bar = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .column_spacing(u32::try_from(GAP).unwrap_or(0))
        .row_spacing(u32::try_from(GAP).unwrap_or(0))
        .max_children_per_line(64)
        .margin_top(GAP)
        .margin_bottom(GAP)
        .margin_start(GAP)
        .margin_end(GAP)
        .build();
    let first = editor.tool_buttons.first().cloned();
    for (button, tool) in editor.tool_buttons.iter().zip(Tool::ALL) {
        if let Some(first) = &first
            && first != button
        {
            button.set_group(Some(first));
        }
        let weak = Rc::downgrade(editor);
        button.connect_toggled(move |button| {
            if button.is_active()
                && let Some(editor) = weak.upgrade()
            {
                editor.choose(tool);
            }
        });
        bar.insert(button, -1);
    }
    let shots = &editor.strings.shots;
    let buttons: [(&str, EditorKey); 7] = [
        (shots.color, EditorKey::NextColor),
        (shots.width, EditorKey::NextWidth),
        (shots.undo, EditorKey::Undo),
        (shots.redo, EditorKey::Redo),
        (shots.copy, EditorKey::Copy),
        (shots.save_as, EditorKey::Save),
        (shots.pin_to_screen, EditorKey::Pin),
    ];
    for (label, key) in buttons {
        let button = gtk::Button::builder()
            .label(label)
            .focus_on_click(false)
            .build();
        let weak = Rc::downgrade(editor);
        button.connect_clicked(move |_| {
            if let Some(editor) = weak.upgrade() {
                editor.run(key);
            }
        });
        bar.insert(&button, -1);
    }
    bar.insert(&editor.swatch, -1);
    bar
}

/// The editor's keys on the whole window (the text box keeps the keys it uses).
pub(super) fn connect_keys(editor: &Rc<Editor>) {
    let keys = gtk::EventControllerKey::new();
    let weak = Rc::downgrade(editor);
    keys.connect_key_pressed(move |_, key, _, state| {
        let Some(command) = editor_key(key.into_glib(), held(state)) else {
            return glib::Propagation::Proceed;
        };
        if let Some(editor) = weak.upgrade() {
            editor.run(command);
        }
        glib::Propagation::Stop
    });
    editor.window.add_controller(keys);
}

/// Closing the window asks first when there are edits not kept.
pub(super) fn connect_close(editor: &Rc<Editor>) {
    keep_while_open(&editor.window, Rc::clone(editor), || {});
    let weak = Rc::downgrade(editor);
    editor.window.connect_close_request(move |_| {
        if let Some(editor) = weak.upgrade()
            && editor.state.borrow().edited
        {
            editor.ask_to_close();
            return glib::Propagation::Stop;
        }
        hooks::note("editor closed");
        glib::Propagation::Proceed
    });
}

impl Editor {
    /// A button or its key.
    pub(super) fn run(self: &Rc<Self>, key: EditorKey) {
        match key {
            EditorKey::Tool(tool) => self.choose(tool),
            EditorKey::NextColor | EditorKey::NextWidth => {
                {
                    let mut state = self.state.borrow_mut();
                    state.palette = if key == EditorKey::NextColor {
                        state.palette.next_color()
                    } else {
                        state.palette.next_width()
                    };
                }
                self.swatch.queue_draw();
            }
            EditorKey::Undo => {
                if self.document.undo() {
                    self.render();
                }
            }
            EditorKey::Redo => {
                if self.document.redo() {
                    self.render();
                }
            }
            EditorKey::Copy => self.finish(false),
            EditorKey::Pin => self.finish(true),
            EditorKey::Save => self.save(),
            EditorKey::DeleteSelected => {
                let selected = self.state.borrow_mut().selected.take();
                if let Some(id) = selected {
                    self.change(AnnotationCommand::Delete { ids: vec![id] });
                }
            }
            EditorKey::Close => self.window.close(),
        }
    }

    /// Copies or pins the result, keeps it in the history with its shapes, then closes.
    fn finish(&self, pin: bool) {
        self.commit_text();
        let Some((png, pixels)) = self.exported() else {
            return;
        };
        self.record(png.clone(), &pixels);
        if pin {
            pins::open(&self.desk, self.strings, &pixels, png, None);
        } else if copy_png(png, pixels.width, pixels.height) {
            hooks::note("editor copied");
        }
        self.window.destroy();
    }

    /// Asks where to save the result and writes it there; it is kept in the history too, and
    /// the editor stays open.
    fn save(self: &Rc<Self>) {
        self.commit_text();
        let Some((png, pixels)) = self.exported() else {
            return;
        };
        let weak = Rc::downgrade(self);
        let saved_png = png.clone();
        saving::save_png(
            &self.desk.application,
            Some(&self.window),
            png,
            self.strings,
            move || {
                if let Some(editor) = weak.upgrade() {
                    editor.record(saved_png, &pixels);
                }
            },
        );
    }

    /// Keeps the result in the history as an edited image.
    fn record(&self, png: Vec<u8>, pixels: &Rgba) {
        self.state.borrow_mut().edited = false;
        let source: Option<SavedAnnotation> = self.saved_source();
        self.desk.record(png, pixels, ImageOrigin::Edited, source);
    }

    fn ask_to_close(&self) {
        let shots = &self.strings.shots;
        let window = self.window.downgrade();
        dialogs::show(
            &self.desk.application,
            shots.editor_title,
            shots.discard_changes,
            &[shots.discard, self.strings.cancel],
            move |choice| {
                if choice == 0
                    && let Some(window) = window.upgrade()
                {
                    hooks::note("editor closed");
                    window.destroy();
                }
            },
        );
    }

    /// Opens a text box at area point (`x`, `y`) for text starting at image point `origin`.
    pub(super) fn open_text_box(self: &Rc<Self>, x: f64, y: f64, origin: AnnotationPoint) {
        let view = gtk::TextView::builder()
            .wrap_mode(gtk::WrapMode::WordChar)
            .build();
        let frame = gtk::Frame::builder()
            .child(&view)
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Start)
            .width_request(TEXT_BOX.0)
            .height_request(TEXT_BOX.1)
            .margin_start(super::whole(x).max(0))
            .margin_top(super::whole(y).max(0))
            .build();
        self.overlay.add_overlay(&frame);
        connect_text_box(self, &view);
        self.state.borrow_mut().text = Some(TextBox {
            frame,
            view: view.clone(),
            origin,
        });
        view.grab_focus();
    }

    /// Adds the typed text as a text shape and closes the box.
    pub(super) fn commit_text(&self) {
        let Some(text_box) = self.state.borrow_mut().text.take() else {
            return;
        };
        let buffer = text_box.view.buffer();
        let text = buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), false)
            .to_string();
        self.overlay.remove_overlay(&text_box.frame);
        if !text.trim().is_empty() {
            let style = self.state.borrow().palette.style();
            self.change(AnnotationCommand::Add {
                kind: AnnotationShapeKind::Text {
                    origin: text_box.origin,
                    text,
                    font_size: TEXT_SIZE,
                },
                style,
            });
        }
        self.area.grab_focus();
    }

    /// Closes the box without keeping its text.
    fn drop_text(&self) {
        let Some(text_box) = self.state.borrow_mut().text.take() else {
            return;
        };
        self.overlay.remove_overlay(&text_box.frame);
        self.area.grab_focus();
    }
}

/// The text box's keys: Ctrl+Enter keeps the text, Esc drops it; leaving the box keeps it.
fn connect_text_box(editor: &Rc<Editor>, view: &gtk::TextView) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = Rc::downgrade(editor);
    keys.connect_key_pressed(move |_, key, _, state| {
        let Some(editor) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let enter = key == gdk::Key::Return || key == gdk::Key::KP_Enter;
        if key == gdk::Key::Escape {
            editor.drop_text();
        } else if enter && state.contains(gdk::ModifierType::CONTROL_MASK) {
            editor.commit_text();
        } else {
            return glib::Propagation::Proceed;
        }
        glib::Propagation::Stop
    });
    view.add_controller(keys);
    let focus = gtk::EventControllerFocus::new();
    let weak = Rc::downgrade(editor);
    focus.connect_leave(move |_| {
        if let Some(editor) = weak.upgrade() {
            // Not while the box is being taken away: it is gone by then.
            glib::idle_add_local_once(move || editor.commit_text());
        }
    });
    view.add_controller(focus);
}
