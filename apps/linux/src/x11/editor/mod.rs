//! The annotation editor, as on Windows: a window with a row of buttons over the image. A drag
//! draws a shape with the chosen tool (Shift: squares, circles, 45° lines); the core keeps the
//! document and renders the result after each edit, the window only shows it and outlines the
//! shape under way. The select tool moves a shape (Delete removes it), the text tool opens a box
//! to type in (Ctrl+Enter keeps the text, Esc drops it), the eraser deletes what it passes over
//! and the crop tool keeps the part dragged out. Keys: the tool letters, Ctrl+Z / Ctrl+Y,
//! Ctrl+C copy, Ctrl+S save, Alt+T pin, Esc.
//!
//! `draw` paints the image and the marks, `actions` runs the buttons, keys and the text box.

mod actions;
mod draw;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use cy_ffi::{
    AnnotationCommand, AnnotationDocument, AnnotationPoint, AnnotationRect, ExportImageFormat,
    SavedAnnotation,
};
use gtk4 as gtk;
use gtk4::prelude::*;
use gtk4::{cairo, glib};

use super::shots::{Desk, held, screen_scale, surface};
use super::{hooks, log};
use crate::annotate::font::{FC_MATCH, FC_MATCH_ARGS, FONT_CANDIDATES, parse_fc_match};
use crate::annotate::{
    ERASER_RADIUS, Palette, Tool, View, click_shape, crop_box, drag_shape, stroke_shape,
};
use crate::image::{self, Rgba};
use crate::strings::Strings;

/// Window size around the image, and its limits, in logical pixels (as on Windows).
const MARGIN_WIDTH: i32 = 40;
const MARGIN_HEIGHT: i32 = 120;
const MIN_WIDTH: i32 = 720;
const MIN_HEIGHT: i32 = 480;
/// Space between the buttons, in logical pixels.
const GAP: i32 = 4;
/// Side of the colour swatch, in logical pixels.
const SWATCH: i32 = 22;

/// A drag under way on the image.
struct Drag {
    start: AnnotationPoint,
    current: AnnotationPoint,
    points: Vec<AnnotationPoint>,
}

/// Text being typed: a box over the image, and where its first line starts.
struct TextBox {
    frame: gtk::Frame,
    view: gtk::TextView,
    origin: AnnotationPoint,
}

/// What changes while the editor is open.
struct State {
    /// The rendered document.
    composite: Option<cairo::ImageSurface>,
    tool: Tool,
    palette: Palette,
    drag: Option<Drag>,
    /// The shape chosen with the select tool.
    selected: Option<u64>,
    /// The text being typed with the text tool.
    text: Option<TextBox>,
    /// Edits not yet copied, saved or pinned.
    edited: bool,
}

/// One open editor.
struct Editor {
    desk: Rc<Desk>,
    strings: &'static Strings,
    document: Arc<AnnotationDocument>,
    /// The image under the shapes and its pixels per pixel of the screen, kept with every result
    /// so the shapes can be changed again later.
    base_png: Vec<u8>,
    scale: f32,
    width: u32,
    height: u32,
    window: gtk::Window,
    overlay: gtk::Overlay,
    area: gtk::DrawingArea,
    swatch: gtk::DrawingArea,
    tool_buttons: Vec<gtk::ToggleButton>,
    state: RefCell<State>,
}

/// Opens an editor on `png`; false when the image cannot be read (the caller says so).
pub(crate) fn open(desk: &Rc<Desk>, strings: &'static Strings, png: Vec<u8>) -> bool {
    let Ok(document) = AnnotationDocument::from_png(png.clone(), 1.0) else {
        return false;
    };
    show(desk, strings, document, png, 1.0);
    true
}

/// Opens an image made in the editor with its shapes, to change them again; false when it
/// cannot be read.
pub(crate) fn open_saved(
    desk: &Rc<Desk>,
    strings: &'static Strings,
    saved: SavedAnnotation,
) -> bool {
    let SavedAnnotation {
        base_png,
        scale,
        document,
    } = saved;
    let Ok(document) = AnnotationDocument::from_saved(base_png.clone(), scale, document) else {
        return false;
    };
    show(desk, strings, document, base_png, scale);
    true
}

fn show(
    desk: &Rc<Desk>,
    strings: &'static Strings,
    document: Arc<AnnotationDocument>,
    base_png: Vec<u8>,
    scale: f32,
) {
    load_font(&document);
    let (width, height) = (document.image_width(), document.image_height());
    let window = gtk::Window::builder()
        .application(&desk.application)
        .title(strings.shots.editor_title)
        .build();
    let (window_width, window_height) = window_size(width, height);
    window.set_default_size(window_width, window_height);
    let area = gtk::DrawingArea::builder()
        .hexpand(true)
        .vexpand(true)
        .focusable(true)
        .build();
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&area));
    let swatch = gtk::DrawingArea::builder()
        .content_width(SWATCH)
        .content_height(SWATCH)
        .valign(gtk::Align::Center)
        .build();
    let tool_buttons = Tool::ALL
        .iter()
        .zip(strings.shots.tools)
        .map(|(tool, name)| {
            let label = format!("{name} ({})", tool.key().to_ascii_uppercase());
            gtk::ToggleButton::builder()
                .label(label)
                .focus_on_click(false)
                .build()
        })
        .collect::<Vec<_>>();
    let editor = Rc::new(Editor {
        desk: Rc::clone(desk),
        strings,
        document,
        base_png,
        scale,
        width,
        height,
        window: window.clone(),
        overlay: overlay.clone(),
        area,
        swatch,
        tool_buttons,
        state: RefCell::new(State {
            composite: None,
            tool: Tool::Rect,
            palette: Palette::new(),
            drag: None,
            selected: None,
            text: None,
            edited: false,
        }),
    });
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.append(&actions::toolbar(&editor));
    content.append(&overlay);
    window.set_child(Some(&content));
    editor.render();
    editor.show_tool();
    draw::connect(&editor);
    connect_gestures(&editor);
    actions::connect_keys(&editor);
    actions::connect_close(&editor);
    window.present();
    editor.area.grab_focus();
    hooks::note("editor");
    if hooks::annotate_test() {
        editor.test_annotation();
    }
}

/// The window's size for an image of `width` × `height` pixels, in logical pixels.
fn window_size(width: u32, height: u32) -> (i32, i32) {
    let scale = screen_scale();
    let logical = |pixels: u32| i32::try_from(pixels).unwrap_or(i32::MAX) / scale;
    let (screen_width, screen_height) = super::shots::monitors()
        .first()
        .map_or((MIN_WIDTH * 2, MIN_HEIGHT * 2), |(_, monitor)| {
            (monitor.width, monitor.height)
        });
    let clamp =
        |wanted: i32, least: i32, screen: i32| wanted.clamp(least, (screen * 9 / 10).max(least));
    (
        clamp(
            logical(width).saturating_add(MARGIN_WIDTH),
            MIN_WIDTH,
            screen_width,
        ),
        clamp(
            logical(height).saturating_add(MARGIN_HEIGHT),
            MIN_HEIGHT,
            screen_height,
        ),
    )
}

/// Hands the core a font that covers Chinese and Latin text, for text and step numbers: the one
/// fontconfig names, else a known file.
fn load_font(document: &AnnotationDocument) {
    let named = std::process::Command::new(FC_MATCH)
        .args(FC_MATCH_ARGS)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| parse_fc_match(&String::from_utf8_lossy(&output.stdout)));
    let candidates = named.into_iter().chain(
        FONT_CANDIDATES
            .iter()
            .map(|(file, index)| (std::path::PathBuf::from(file), *index)),
    );
    for (file, index) in candidates {
        if let Ok(bytes) = std::fs::read(&file)
            && document.set_font(Some(bytes), index).is_ok()
        {
            return;
        }
    }
    log("no font for annotation text was found");
}

fn connect_gestures(editor: &Rc<Editor>) {
    let drag = gtk::GestureDrag::builder().button(1).build();
    let weak = Rc::downgrade(editor);
    drag.connect_drag_begin(move |_, x, y| {
        if let Some(editor) = weak.upgrade() {
            editor.begin_drag(x, y);
        }
    });
    let weak = Rc::downgrade(editor);
    drag.connect_drag_update(move |gesture, dx, dy| {
        if let (Some(editor), Some((x, y))) = (weak.upgrade(), gesture.start_point()) {
            editor.move_drag(x + dx, y + dy);
        }
    });
    let weak = Rc::downgrade(editor);
    drag.connect_drag_end(move |gesture, _, _| {
        if let Some(editor) = weak.upgrade() {
            let constrain = held(gesture.current_event_state()).shift;
            editor.finish_drag(constrain);
        }
    });
    editor.area.add_controller(drag);
}

// Window coordinates are far inside the i32 range.
#[allow(clippy::cast_possible_truncation)]
fn whole(value: f64) -> i32 {
    value.round() as i32
}

impl Editor {
    /// Where the image sits in the drawing area.
    fn view(&self) -> View {
        View::fit_scaled(
            (self.width, self.height),
            (0, 0, self.area.width(), self.area.height()),
            self.area.scale_factor(),
        )
    }

    /// Renders the document for drawing.
    fn render(&self) {
        // Image sides are far below the range where f32 loses whole pixels.
        #[allow(clippy::cast_precision_loss)]
        let whole_image = AnnotationRect {
            x: 0.0,
            y: 0.0,
            width: self.width as f32,
            height: self.height as f32,
        };
        match self.document.render_region(whole_image) {
            Ok(region) => {
                let pixels = Rgba {
                    width: region.width,
                    height: region.height,
                    pixels: region.rgba,
                };
                self.state.borrow_mut().composite = surface(&pixels);
            }
            Err(error) => log(&format!("the annotation could not be rendered: {error}")),
        }
        self.area.queue_draw();
    }

    fn begin_drag(self: &Rc<Self>, x: f64, y: f64) {
        // A click elsewhere ends the text being typed.
        self.commit_text();
        let point = self.view().to_image(whole(x), whole(y));
        let tool = self.state.borrow().tool;
        match tool {
            Tool::Text => {
                self.open_text_box(x, y, point);
                return;
            }
            Tool::Select => {
                self.state.borrow_mut().selected = self.document.hit_test(point);
            }
            _ => {}
        }
        self.area.grab_focus();
        self.state.borrow_mut().drag = Some(Drag {
            start: point,
            current: point,
            points: vec![point],
        });
        self.area.queue_draw();
    }

    fn move_drag(&self, x: f64, y: f64) {
        let point = self.view().to_image(whole(x), whole(y));
        if let Some(drag) = self.state.borrow_mut().drag.as_mut() {
            drag.current = point;
            drag.points.push(point);
        }
        self.area.queue_draw();
    }

    /// Adds the shape the finished gesture made, if any.
    fn finish_drag(&self, constrain: bool) {
        let (drag, tool, palette, selected) = {
            let mut state = self.state.borrow_mut();
            let Some(drag) = state.drag.take() else {
                return;
            };
            (drag, state.tool, state.palette, state.selected)
        };
        let edit = match tool {
            Tool::Select => selected.and_then(|id| {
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
        let kind = if tool.is_stroke() {
            stroke_shape(tool, &drag.points)
        } else {
            drag_shape(tool, drag.start, drag.current, constrain, palette.width())
                .or_else(|| click_shape(tool, drag.start))
        };
        match kind {
            Some(kind) => self.change(AnnotationCommand::Add {
                kind,
                style: palette.style(),
            }),
            None => self.area.queue_draw(),
        }
    }

    /// Applies one edit and renders the result.
    fn change(&self, command: AnnotationCommand) {
        match self.document.apply(command) {
            Ok(_) => {
                self.state.borrow_mut().edited = true;
                self.render();
            }
            Err(error) => log(&format!("the edit was refused: {error}")),
        }
    }

    /// Chooses a tool: the text being typed is kept, and the selection goes with the select tool.
    fn choose(&self, tool: Tool) {
        {
            let mut state = self.state.borrow_mut();
            if state.tool == tool {
                return;
            }
            if tool != Tool::Select {
                state.selected = None;
            }
            state.tool = tool;
        }
        self.show_tool();
        self.area.queue_draw();
    }

    /// Presses the chosen tool's button and releases the others.
    fn show_tool(&self) {
        let tool = self.state.borrow().tool;
        for (button, each) in self.tool_buttons.iter().zip(Tool::ALL) {
            button.set_active(each == tool);
        }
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

    /// The smoke test's edit: a rectangle drawn with the default tool, as a drag would.
    fn test_annotation(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            let Some(editor) = weak.upgrade() else { return };
            let start = AnnotationPoint { x: 8.0, y: 8.0 };
            let end = AnnotationPoint { x: 40.0, y: 32.0 };
            editor.state.borrow_mut().drag = Some(Drag {
                start,
                current: end,
                points: vec![start, end],
            });
            editor.finish_drag(false);
            hooks::note("annotated");
        });
    }
}
