//! Painting the editor: the rendered document fitted into the area, the outline of the shape
//! under way in the chosen colour (the core renders it once it is added), a dotted frame around
//! the selected shape and a dashed one around the crop box; and the colour swatch.

use std::rc::Rc;

use cy_ffi::{AnnotationColor, AnnotationPoint, AnnotationRect};
use gtk4::cairo;
use gtk4::prelude::*;

use super::Editor;
use crate::annotate::{Tool, View};
use crate::x11::log;

/// The window's background.
const BACKGROUND: f64 = 0.95;
/// The selection and crop frames: blue (as on Windows).
const MARK_COLOR: (f64, f64, f64) = (0.0, 122.0 / 255.0, 1.0);
/// Space between a frame and what it marks, in logical pixels.
const MARK_GAP: f64 = 2.0;

/// Draws the area and the swatch from the editor's state.
pub(super) fn connect(editor: &Rc<Editor>) {
    let weak = Rc::downgrade(editor);
    editor.area.set_draw_func(move |_, context, _, _| {
        if let Some(editor) = weak.upgrade() {
            paint(&editor, context);
        }
    });
    let weak = Rc::downgrade(editor);
    editor
        .swatch
        .set_draw_func(move |_, context, width, height| {
            if let Some(editor) = weak.upgrade() {
                let color = editor.state.borrow().palette.color();
                set_color(context, color);
                context.rectangle(0.0, 0.0, f64::from(width), f64::from(height));
                let _ = context.fill();
            }
        });
}

fn paint(editor: &Editor, context: &cairo::Context) {
    let view = editor.view();
    context.set_source_rgb(BACKGROUND, BACKGROUND, BACKGROUND);
    let _ = context.paint();
    let state = editor.state.borrow();
    if let Some(composite) = &state.composite {
        let painted = context.save().and_then(|()| {
            context.translate(f64::from(view.left), f64::from(view.top));
            context.scale(f64::from(view.scale), f64::from(view.scale));
            context.set_source_surface(composite, 0.0, 0.0)?;
            context.paint()?;
            context.restore()
        });
        if let Err(error) = painted {
            log(&format!("the editor could not be drawn: {error}"));
        }
    }
    if let Some(drag) = &state.drag {
        let pen = Pen {
            tool: state.tool,
            color: state.palette.color(),
            width: f64::from(state.palette.width() * view.scale).max(1.0),
        };
        draw_gesture(
            context,
            view,
            pen,
            (&drag.start, &drag.current, &drag.points),
        );
    }
    let selection = state
        .selected
        .and_then(|id| editor.document.selection_bounds(vec![id]));
    let marks = [(selection, 1.0), (editor.document.crop(), 4.0)];
    for (rect, dash) in marks
        .into_iter()
        .filter_map(|(rect, dash)| rect.map(|rect| (rect, dash)))
    {
        draw_mark(context, view, rect, dash);
    }
}

/// How the shape under way is outlined.
#[derive(Clone, Copy)]
struct Pen {
    tool: Tool,
    color: AnnotationColor,
    /// Line width in window pixels.
    width: f64,
}

/// Outlines the shape under way: a box, an ellipse, a line, or the stroke's path.
fn draw_gesture(
    context: &cairo::Context,
    view: View,
    pen: Pen,
    (start, current, points): (&AnnotationPoint, &AnnotationPoint, &[AnnotationPoint]),
) {
    let at = |point: &AnnotationPoint| {
        let (x, y) = view.to_window(*point);
        (f64::from(x), f64::from(y))
    };
    let ((x0, y0), (x1, y1)) = (at(start), at(current));
    set_color(context, pen.color);
    context.set_line_width(pen.width);
    match pen.tool {
        Tool::Rect | Tool::Mosaic | Tool::Blur | Tool::Crop => {
            context.rectangle(x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs());
        }
        Tool::Ellipse => {
            let (width, height) = ((x1 - x0).abs(), (y1 - y0).abs());
            if width < 1.0 || height < 1.0 {
                return;
            }
            let _ = context.save();
            context.translate(f64::midpoint(x0, x1), f64::midpoint(y0, y1));
            context.scale(width / 2.0, height / 2.0);
            context.arc(0.0, 0.0, 1.0, 0.0, std::f64::consts::TAU);
            let _ = context.restore();
        }
        Tool::Line | Tool::Arrow => {
            context.move_to(x0, y0);
            context.line_to(x1, y1);
        }
        Tool::Pen | Tool::Highlighter | Tool::Eraser => {
            let mut path = points.iter().map(at);
            if let Some((x, y)) = path.next() {
                context.move_to(x, y);
            }
            for (x, y) in path {
                context.line_to(x, y);
            }
        }
        Tool::Step | Tool::Text | Tool::Select => return,
    }
    let _ = context.stroke();
}

/// A thin blue frame around `rect` (image pixels), dashed with `dash`-pixel dashes.
fn draw_mark(context: &cairo::Context, view: View, rect: AnnotationRect, dash: f64) {
    let (left, top) = view.to_window(AnnotationPoint {
        x: rect.x,
        y: rect.y,
    });
    let (right, bottom) = view.to_window(AnnotationPoint {
        x: rect.x + rect.width,
        y: rect.y + rect.height,
    });
    let (red, green, blue) = MARK_COLOR;
    context.set_source_rgb(red, green, blue);
    context.set_line_width(1.0);
    context.set_dash(&[dash, dash], 0.0);
    context.rectangle(
        f64::from(left) - MARK_GAP,
        f64::from(top) - MARK_GAP,
        f64::from(right - left) + MARK_GAP * 2.0,
        f64::from(bottom - top) + MARK_GAP * 2.0,
    );
    let _ = context.stroke();
    context.set_dash(&[], 0.0);
}

fn set_color(context: &cairo::Context, color: AnnotationColor) {
    let channel = |value: u8| f64::from(value) / 255.0;
    context.set_source_rgba(
        channel(color.r),
        channel(color.g),
        channel(color.b),
        channel(color.a),
    );
}
