//! Choosing the area: the frozen screen is shown full screen, one window per monitor, and the
//! user drags out an area (as on Windows: the keys held at the end choose what happens; Enter
//! takes the whole screen; Esc or a right click cancels). The size of the area is shown beside
//! it. A drag stays on the monitor it started on.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk4 as gtk;
use gtk4::glib::translate::IntoGlib;
use gtk4::prelude::*;
use gtk4::{cairo, gdk, glib};

use super::{held, monitors};
use crate::input::keysym;
use crate::screenshot::{Area, Frozen, Intent, Monitor, Point};
use crate::x11::{hooks, log};

/// The selection's outline: 2 px of blue (as on Windows).
const OUTLINE_WIDTH: f64 = 2.0;
const OUTLINE_COLOR: (f64, f64, f64) = (0.0, 122.0 / 255.0, 1.0);
/// The size label: its text size, padding and distance from the area, in logical pixels.
const LABEL_SIZE: f64 = 13.0;
const LABEL_PADDING: f64 = 4.0;
const LABEL_GAP: f64 = 6.0;

/// What the user chose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Selected {
    pub(crate) area: Area,
    pub(crate) intent: Intent,
}

type Done = Box<dyn FnOnce(Option<Selected>)>;

/// The selection under way, shared by the monitors' windows.
struct Overlay {
    frozen: Rc<Frozen>,
    /// The frozen screen for cairo (the same bytes: X11's BGRX is cairo's RGB24).
    surface: cairo::ImageSurface,
    windows: RefCell<Vec<gtk::Window>>,
    areas: RefCell<Vec<gtk::DrawingArea>>,
    /// The drag's corners (physical pixels) and the monitor it is on.
    drag: Cell<Option<(Point, Point, Monitor)>>,
    done: RefCell<Option<Done>>,
}

/// Shows `frozen` full screen and calls `done` with the chosen area, or `None` when cancelled;
/// false (and `done` is not called) when nothing could be shown.
pub(crate) fn select(
    application: &gtk::Application,
    frozen: Rc<Frozen>,
    done: impl FnOnce(Option<Selected>) + 'static,
) -> bool {
    let bounds = frozen.bounds;
    let surface = match cairo::ImageSurface::create_for_data(
        frozen.bgra.clone(),
        cairo::Format::Rgb24,
        bounds.width,
        bounds.height,
        bounds.width * 4,
    ) {
        Ok(surface) => surface,
        Err(error) => {
            log(&format!("the frozen screen could not be shown: {error}"));
            return false;
        }
    };
    let overlay = Rc::new(Overlay {
        frozen,
        surface,
        windows: RefCell::default(),
        areas: RefCell::default(),
        drag: Cell::new(None),
        done: RefCell::new(Some(Box::new(done))),
    });
    for (gdk_monitor, monitor) in monitors() {
        let window = window_for(application, &overlay, &gdk_monitor, monitor);
        overlay.windows.borrow_mut().push(window);
    }
    let windows = overlay.windows.borrow().clone();
    if windows.is_empty() {
        return false;
    }
    for window in &windows {
        window.present();
    }
    true
}

fn window_for(
    application: &gtk::Application,
    overlay: &Rc<Overlay>,
    gdk_monitor: &gdk::Monitor,
    monitor: Monitor,
) -> gtk::Window {
    let window = gtk::Window::builder()
        .application(application)
        .title("Supercy")
        .decorated(false)
        .default_width(monitor.width)
        .default_height(monitor.height)
        .build();
    let area = gtk::DrawingArea::new();
    area.set_focusable(true);
    area.set_cursor_from_name(Some("crosshair"));
    let weak = Rc::downgrade(overlay);
    area.set_draw_func(move |_, context, _, _| {
        if let Some(overlay) = weak.upgrade() {
            overlay.draw(context, monitor);
        }
    });
    connect_drag(&area, overlay, monitor);
    connect_keys(&window, overlay);
    let cancel = gtk::GestureClick::builder().button(3).build();
    let weak = Rc::downgrade(overlay);
    cancel.connect_released(move |_, _, _, _| {
        if let Some(overlay) = weak.upgrade() {
            overlay.finish(None);
        }
    });
    area.add_controller(cancel);
    window.set_child(Some(&area));
    window.fullscreen_on_monitor(gdk_monitor);
    window.connect_map(|_| hooks::note("overlay"));
    // The windows own the selection (the other handlers only refer to it), until `finish`
    // destroys them.
    let owner = Rc::clone(overlay);
    window.connect_close_request(move |_| {
        owner.finish(None);
        glib::Propagation::Proceed
    });
    overlay.areas.borrow_mut().push(area);
    window
}

fn connect_drag(area: &gtk::DrawingArea, overlay: &Rc<Overlay>, monitor: Monitor) {
    let drag = gtk::GestureDrag::builder().button(1).build();
    let weak = Rc::downgrade(overlay);
    drag.connect_drag_begin(move |_, x, y| {
        if let Some(overlay) = weak.upgrade() {
            let start = monitor.to_screen(x, y);
            overlay.drag.set(Some((start, start, monitor)));
            overlay.redraw();
        }
    });
    let weak = Rc::downgrade(overlay);
    drag.connect_drag_update(move |gesture, dx, dy| {
        let (Some(overlay), Some((x, y))) = (weak.upgrade(), gesture.start_point()) else {
            return;
        };
        if let Some((start, _, monitor)) = overlay.drag.get() {
            let current = monitor.to_screen(x + dx, y + dy);
            overlay.drag.set(Some((start, current, monitor)));
            overlay.redraw();
        }
    });
    let weak = Rc::downgrade(overlay);
    drag.connect_drag_end(move |gesture, dx, dy| {
        let (Some(overlay), Some((x, y))) = (weak.upgrade(), gesture.start_point()) else {
            return;
        };
        let Some((start, _, monitor)) = overlay.drag.take() else {
            return;
        };
        let end = monitor.to_screen(x + dx, y + dy);
        let area = Area::between(start, end, monitor.physical());
        if area.is_area() {
            let intent = Intent::of(held(gesture.current_event_state()));
            overlay.finish(Some(Selected { area, intent }));
        } else {
            overlay.redraw();
        }
    });
    area.add_controller(drag);
}

fn connect_keys(window: &gtk::Window, overlay: &Rc<Overlay>) {
    let keys = gtk::EventControllerKey::new();
    let weak = Rc::downgrade(overlay);
    keys.connect_key_pressed(move |_, key, _, _| {
        let Some(overlay) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        match key.to_lower().into_glib() {
            keysym::ESCAPE => overlay.finish(None),
            keysym::RETURN | keysym::KP_ENTER => {
                let area = overlay.frozen.bounds;
                overlay.finish(Some(Selected {
                    area,
                    intent: Intent::Copy,
                }));
            }
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    window.add_controller(keys);
}

impl Overlay {
    /// Ends the selection once: every window closes, then `done` runs.
    fn finish(&self, selected: Option<Selected>) {
        let Some(done) = self.done.borrow_mut().take() else {
            return;
        };
        let windows = std::mem::take(&mut *self.windows.borrow_mut());
        self.areas.borrow_mut().clear();
        for window in windows {
            window.destroy();
        }
        done(selected);
    }

    fn redraw(&self) {
        for area in self.areas.borrow().iter() {
            area.queue_draw();
        }
    }

    /// Draws the monitor's part of the frozen screen, then the area being dragged out and its
    /// size, in the window's logical pixels.
    fn draw(&self, context: &cairo::Context, monitor: Monitor) {
        let origin = monitor.physical();
        let scale = f64::from(monitor.scale.max(1));
        let painted = context.save().and_then(|()| {
            context.scale(1.0 / scale, 1.0 / scale);
            context.set_source_surface(
                &self.surface,
                -f64::from(origin.x),
                -f64::from(origin.y),
            )?;
            context.paint()?;
            context.restore()
        });
        if let Err(error) = painted {
            log(&format!("the overlay could not be drawn: {error}"));
            return;
        }
        let Some((start, current, on)) = self.drag.get() else {
            return;
        };
        if on != monitor {
            return;
        }
        let area = Area::between(start, current, origin);
        let left = f64::from(area.x - origin.x) / scale;
        let top = f64::from(area.y - origin.y) / scale;
        let (width, height) = (
            f64::from(area.width) / scale,
            f64::from(area.height) / scale,
        );
        let (red, green, blue) = OUTLINE_COLOR;
        context.set_source_rgb(red, green, blue);
        context.set_line_width(OUTLINE_WIDTH);
        context.rectangle(left, top, width, height);
        let _ = context.stroke();
        draw_label(context, &area.label(), left, top);
    }
}

/// The area's size in a dark box above its left-top corner (inside it near the screen's top).
fn draw_label(context: &cairo::Context, text: &str, left: f64, top: f64) {
    context.set_font_size(LABEL_SIZE);
    let Ok(extents) = context.text_extents(text) else {
        return;
    };
    let box_width = extents.x_advance() + LABEL_PADDING * 2.0;
    let box_height = LABEL_SIZE + LABEL_PADDING * 2.0;
    let mut box_top = top - LABEL_GAP - box_height;
    if box_top < 0.0 {
        box_top = top + LABEL_GAP;
    }
    context.set_source_rgba(0.0, 0.0, 0.0, 0.7);
    context.rectangle(left, box_top, box_width, box_height);
    let _ = context.fill();
    context.set_source_rgb(1.0, 1.0, 1.0);
    context.move_to(
        left + LABEL_PADDING,
        box_top + LABEL_PADDING + LABEL_SIZE * 0.8,
    );
    let _ = context.show_text(text);
}
