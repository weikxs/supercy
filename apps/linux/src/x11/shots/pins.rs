//! Images pinned to the screen: borderless windows above the others, out of the taskbar (as on
//! Windows). Drag one to move it, turn the wheel to zoom around the pointer, double-click or
//! press Esc to close it; a right click offers Copy, Save As and Close. Each window owns its
//! image and lets it go when it closes.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gtk4 as gtk;
use gtk4::prelude::*;
use gtk4::{cairo, gdk, gio, glib};

use super::{Desk, copy_png, saving, screen_scale, surface};
use crate::image::Rgba;
use crate::pin::{anchored, size, wheel_delta, zoomed};
use crate::strings::Strings;
use crate::x11::screen::xid;
use crate::x11::{hooks, log};

/// Time for the window manager to take a new window on before it is asked to keep it above.
const SETTLE: Duration = Duration::from_millis(100);
/// A drag longer than this (logical pixels) moves the pin.
const DRAG_THRESHOLD: f64 = 3.0;

/// What one pin keeps.
struct Pin {
    desk: Rc<Desk>,
    strings: &'static Strings,
    window: gtk::Window,
    area: gtk::DrawingArea,
    image: cairo::ImageSurface,
    width: u32,
    height: u32,
    /// The image as PNG, for Copy and Save As.
    png: Vec<u8>,
    zoom: Cell<f32>,
    /// Physical pixels per logical pixel.
    scale: i32,
}

/// Pins `image` (encoded as `png`) with its left-top corner at `at` (physical pixels of the
/// root window), or where the window manager puts it; false when it could not be shown.
pub(crate) fn open(
    desk: &Rc<Desk>,
    strings: &'static Strings,
    image: &Rgba,
    png: Vec<u8>,
    at: Option<(i32, i32)>,
) -> bool {
    let Some(surface) = surface(image) else {
        return false;
    };
    let window = gtk::Window::builder()
        .application(&desk.application)
        .title(strings.app_name)
        .decorated(false)
        .build();
    let area = gtk::DrawingArea::new();
    area.set_focusable(true);
    window.set_child(Some(&area));
    let pin = Rc::new(Pin {
        desk: Rc::clone(desk),
        strings,
        window: window.clone(),
        area: area.clone(),
        image: surface,
        width: image.width,
        height: image.height,
        png,
        zoom: Cell::new(1.0),
        scale: screen_scale(),
    });
    let (width, height) = pin.logical(size(image.width, image.height, 1.0));
    window.set_default_size(width, height);
    let weak = Rc::downgrade(&pin);
    area.set_draw_func(move |_, context, width, height| {
        if let Some(pin) = weak.upgrade() {
            pin.draw(context, width, height);
        }
    });
    connect_pointer(&pin);
    connect_keys(&pin);
    connect_menu(&pin);
    let weak = Rc::downgrade(&pin);
    window.connect_map(move |_| {
        let weak = weak.clone();
        glib::timeout_add_local_once(SETTLE, move || {
            if let Some(pin) = weak.upgrade() {
                pin.settle(at);
            }
        });
    });
    // The window owns the pin until it is destroyed.
    let owner = Rc::clone(&pin);
    window.connect_destroy(move |_| {
        let _ = &owner;
        hooks::note("pin closed");
    });
    window.present();
    area.grab_focus();
    true
}

fn connect_pointer(pin: &Rc<Pin>) {
    let drag = gtk::GestureDrag::builder().button(1).build();
    let weak = Rc::downgrade(pin);
    let moving = Rc::new(Cell::new(false));
    let started = Rc::clone(&moving);
    drag.connect_drag_begin(move |_, _, _| started.set(false));
    drag.connect_drag_update(move |gesture, dx, dy| {
        let Some(pin) = weak.upgrade() else { return };
        if moving.get() || dx.hypot(dy) < DRAG_THRESHOLD {
            return;
        }
        moving.set(true);
        pin.begin_move(gesture);
    });
    pin.area.add_controller(drag);
    let clicks = gtk::GestureClick::builder().button(1).build();
    let weak = Rc::downgrade(pin);
    clicks.connect_pressed(move |_, presses, _, _| {
        if presses == 2
            && let Some(pin) = weak.upgrade()
        {
            pin.window.destroy();
        }
    });
    pin.area.add_controller(clicks);
    let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    let weak = Rc::downgrade(pin);
    scroll.connect_scroll(move |_, _, dy| {
        if let Some(pin) = weak.upgrade() {
            pin.zoom_by(wheel_delta(dy));
        }
        glib::Propagation::Stop
    });
    pin.area.add_controller(scroll);
}

fn connect_keys(pin: &Rc<Pin>) {
    let keys = gtk::EventControllerKey::new();
    let weak = Rc::downgrade(pin);
    keys.connect_key_pressed(move |_, key, _, _| {
        hooks::note(&format!("pin key {}", key.name().unwrap_or_default()));
        if key != gdk::Key::Escape {
            return glib::Propagation::Proceed;
        }
        if let Some(pin) = weak.upgrade() {
            pin.window.destroy();
        }
        glib::Propagation::Stop
    });
    pin.window.add_controller(keys);
    pin.window.connect_is_active_notify(|window| {
        hooks::note(&format!("pin active {}", window.is_active()));
    });
}

/// A menu entry: its action name and what it does.
type MenuEntry = (&'static str, fn(&Pin));

/// The right-click menu: Copy, Save As, Close.
fn connect_menu(pin: &Rc<Pin>) {
    let shots = &pin.strings.shots;
    let actions = gio::SimpleActionGroup::new();
    let entries: [MenuEntry; 3] = [
        ("copy", Pin::copy),
        ("save", Pin::save),
        ("close", |pin| pin.window.destroy()),
    ];
    for (name, run) in entries {
        let action = gio::SimpleAction::new(name, None);
        let weak = Rc::downgrade(pin);
        action.connect_activate(move |_, _| {
            if let Some(pin) = weak.upgrade() {
                run(&pin);
            }
        });
        actions.add_action(&action);
    }
    pin.window.insert_action_group("pin", Some(&actions));
    let menu = gio::Menu::new();
    menu.append(Some(shots.copy), Some("pin.copy"));
    menu.append(Some(shots.save_as), Some("pin.save"));
    menu.append(Some(pin.strings.close), Some("pin.close"));
    let popover = gtk::PopoverMenu::from_model(Some(&menu));
    popover.set_parent(&pin.area);
    popover.set_has_arrow(false);
    // A popover is not the area's own child: it lets go of the area before the area goes.
    let attached = popover.clone();
    pin.area.connect_destroy(move |_| attached.unparent());
    let click = gtk::GestureClick::builder().button(3).build();
    click.connect_pressed(move |_, _, x, y| {
        // Whole pixels: the click's own.
        #[allow(clippy::cast_possible_truncation)]
        let point = gdk::Rectangle::new(x as i32, y as i32, 1, 1);
        popover.set_pointing_to(Some(&point));
        popover.popup();
    });
    pin.area.add_controller(click);
}

impl Pin {
    /// A size in physical pixels as GTK's logical pixels, at least 1 × 1.
    fn logical(&self, (width, height): (i32, i32)) -> (i32, i32) {
        let side = |pixels: i32| (pixels / self.scale.max(1)).max(1);
        (side(width), side(height))
    }

    fn draw(&self, context: &cairo::Context, width: i32, height: i32) {
        let x_scale = f64::from(width) / f64::from(self.width.max(1));
        let y_scale = f64::from(height) / f64::from(self.height.max(1));
        context.scale(x_scale, y_scale);
        let painted = context
            .set_source_surface(&self.image, 0.0, 0.0)
            .and_then(|()| context.paint());
        if let Err(error) = painted {
            log(&format!("a pin could not be drawn: {error}"));
        }
    }

    /// Once the window manager has the window: above the others, out of the taskbar, and at
    /// `at` when given.
    fn settle(&self, at: Option<(i32, i32)>) {
        let (Some(screen), Some(window)) = (&self.desk.screen, xid(&self.window)) else {
            hooks::note("pinned 0");
            return;
        };
        screen.keep_above(window);
        if let Some((x, y)) = at {
            screen.place(window, x, y, None);
        }
        hooks::note(&format!("pinned {window}"));
    }

    /// Lets the window manager move the pin with the pointer.
    fn begin_move(&self, gesture: &gtk::GestureDrag) {
        let (Some(surface), Some(device), Some((x, y))) = (
            self.window.surface(),
            gesture.device(),
            gesture.start_point(),
        ) else {
            return;
        };
        let Some(toplevel) = surface.dynamic_cast_ref::<gdk::Toplevel>() else {
            return;
        };
        let button = i32::try_from(gesture.current_button()).unwrap_or(1);
        toplevel.begin_move(&device, button, x, y, gesture.current_event_time());
    }

    /// Zooms by a wheel turn of `delta` units, keeping the point under the pointer in place.
    fn zoom_by(&self, delta: i16) {
        let old = size(self.width, self.height, self.zoom.get());
        self.zoom.set(zoomed(self.zoom.get(), delta));
        let new = size(self.width, self.height, self.zoom.get());
        let (width, height) = self.logical(new);
        self.window.set_default_size(width, height);
        if let (Some(screen), Some(window)) = (&self.desk.screen, xid(&self.window))
            && let (Some(origin), Some(pointer)) =
                (screen.origin(window), screen.pointer_in(window))
        {
            let (x, y) = anchored(origin, pointer, old, new);
            screen.place(window, x, y, Some(new));
        }
        self.area.queue_draw();
    }

    /// Puts the image on the clipboard.
    fn copy(&self) {
        if copy_png(self.png.clone(), self.width, self.height) {
            hooks::note("pin copied");
        }
    }

    /// Asks where to save the image and writes it there.
    fn save(&self) {
        saving::save_png(
            &self.desk.application,
            Some(&self.window),
            self.png.clone(),
            self.strings,
            || {},
        );
    }
}
