//! Screenshots, pins and saving: what the overlay, the pins and the editor share. `overlay`
//! chooses the area on the frozen screen, `pins` floats images above the other windows,
//! `saving` asks where to write a PNG.

pub(crate) mod overlay;
pub(crate) mod pins;
pub(crate) mod saving;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use cy_ffi::{
    CapturedImage, ImageFormat, ImageOrigin, PasteRepresentation, SavedAnnotation, SupercyEngine,
};
use gtk4 as gtk;
use gtk4::gdk;
use gtk4::prelude::*;

use super::screen::Screen;
use super::{clipboard, log, now_ms};
use crate::image::{self, Rgba};
use crate::input::Held;
use crate::paste;
use crate::screenshot::Monitor;

/// What the screenshot windows need from the app: the GTK application they belong to, the core
/// that keeps the results, and the X connection for the screen and the window hints (`None`
/// when it could not be made; screenshots are off then and pins stay where GTK puts them).
pub(crate) struct Desk {
    pub(crate) application: gtk::Application,
    pub(crate) engine: Arc<SupercyEngine>,
    pub(crate) screen: Option<Screen>,
}

impl Desk {
    /// Keeps an image in the history: a screenshot, or a result of the editor with the shapes it
    /// was made from (as on Windows, recorded even while recording is paused).
    pub(crate) fn record(
        &self,
        png: Vec<u8>,
        pixels: &Rgba,
        origin: ImageOrigin,
        annotation: Option<SavedAnnotation>,
    ) {
        let thumbnail = image::encode_png(&image::shrink(pixels, image::THUMBNAIL_PIXELS));
        let captured = CapturedImage {
            format: ImageFormat::Png,
            bytes: png,
            width: pixels.width,
            height: pixels.height,
            thumbnail,
            origin,
            annotation,
        };
        if let Err(error) = self.engine.ingest_image(captured, now_ms()) {
            log(&format!("the image was not kept in the history: {error}"));
        }
    }
}

/// Puts a PNG image on the clipboard (marked as Supercy's own, so the watcher does not record it
/// again); false when that failed.
pub(crate) fn copy_png(png: Vec<u8>, width: u32, height: u32) -> bool {
    let picture = PasteRepresentation::Image {
        format: ImageFormat::Png,
        width,
        height,
        bytes: png,
    };
    clipboard::write(&paste::outputs(&[picture], false))
}

/// The monitors with their geometry in GTK's logical pixels and their scale.
pub(crate) fn monitors() -> Vec<(gdk::Monitor, Monitor)> {
    let Some(display) = gdk::Display::default() else {
        return Vec::new();
    };
    let list = display.monitors();
    (0..list.n_items())
        .filter_map(|index| list.item(index).and_downcast::<gdk::Monitor>())
        .map(|monitor| {
            let geometry = monitor.geometry();
            let described = Monitor {
                x: geometry.x(),
                y: geometry.y(),
                width: geometry.width(),
                height: geometry.height(),
                scale: monitor.scale_factor(),
            };
            (monitor, described)
        })
        .collect()
}

/// Physical pixels per logical pixel (on X11 GTK uses one scale for every monitor).
pub(crate) fn screen_scale() -> i32 {
    monitors()
        .first()
        .map_or(1, |(_, monitor)| monitor.scale.max(1))
}

/// Keeps `owner` (which holds `window`) alive while the window is open, and lets it go when
/// the window goes, then runs `on_close`. Holding it in a `destroy` handler would keep the
/// window from ever being destroyed.
pub(crate) fn keep_while_open<T: 'static>(
    window: &gtk::Window,
    owner: Rc<T>,
    on_close: impl Fn() + 'static,
) {
    let slot = RefCell::new(Some(owner));
    window.connect_unrealize(move |_| {
        if slot.borrow_mut().take().is_some() {
            on_close();
        }
    });
}

/// The modifier keys in an event's state.
pub(crate) fn held(state: gdk::ModifierType) -> Held {
    Held {
        ctrl: state.contains(gdk::ModifierType::CONTROL_MASK),
        shift: state.contains(gdk::ModifierType::SHIFT_MASK),
        alt: state.contains(gdk::ModifierType::ALT_MASK),
    }
}

/// A cairo surface of `image`, for drawing it.
pub(crate) fn surface(image: &Rgba) -> Option<gtk4::cairo::ImageSurface> {
    let width = i32::try_from(image.width).ok()?;
    let height = i32::try_from(image.height).ok()?;
    gtk4::cairo::ImageSurface::create_for_data(
        image::cairo_argb32(image),
        gtk4::cairo::Format::ARgb32,
        width,
        height,
        width.checked_mul(4)?,
    )
    .ok()
}
