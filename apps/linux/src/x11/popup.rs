//! The history window: a search field over the list, the selected row's preview beside it, and
//! the keys under them. It only shows; the app connects its signals to the history state.

use std::cell::RefCell;
use std::collections::HashMap;

use gtk4 as gtk;
use gtk4::prelude::*;
use gtk4::{gdk, glib, pango};

use crate::image::Rgba;
use crate::strings::Strings;

/// The window's size, in pixels (as on Windows).
const WIDTH: i32 = 760;
const HEIGHT: i32 = 460;
/// Width of the list beside the preview, in pixels.
const LIST_WIDTH: i32 = 420;
/// Space around and between the parts, in pixels.
const SPACING: i32 = 8;
/// Side of a row's thumbnail, in pixels.
const THUMBNAIL_SIDE: i32 = 40;
/// Bytes per pixel of the decoded pictures.
const RGBA: usize = 4;

/// One listed row: its title and, for an image item, the item's id (for its thumbnail).
pub(crate) struct Row {
    pub(crate) title: String,
    pub(crate) image: Option<String>,
}

/// The history window's widgets.
pub(crate) struct Popup {
    pub(crate) window: gtk::Window,
    pub(crate) entry: gtk::SearchEntry,
    pub(crate) list: gtk::ListBox,
    scroller: gtk::ScrolledWindow,
    hint: gtk::Label,
    empty: gtk::Label,
    /// The selected image, larger.
    picture: gtk::Picture,
    /// The selected row's text (or an image's size).
    preview: gtk::Label,
    /// The thumbnail of each listed image row, by item id.
    thumbnails: RefCell<HashMap<String, gtk::Image>>,
}

impl Popup {
    /// Builds the window, hidden.
    pub(crate) fn new(application: &gtk::Application, strings: &Strings) -> Self {
        let window = gtk::Window::builder()
            .application(application)
            .title(strings.app_name)
            .default_width(WIDTH)
            .default_height(HEIGHT)
            .decorated(false)
            .hide_on_close(true)
            .build();
        let entry = gtk::SearchEntry::new();
        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::Single);
        list.set_activate_on_single_click(true);
        let empty = gtk::Label::new(None);
        empty.set_margin_top(SPACING * 3);
        list.set_placeholder(Some(&empty));
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .width_request(LIST_WIDTH)
            .child(&list)
            .build();
        let (preview_pane, picture, preview) = preview_pane();
        let middle = gtk::Box::new(gtk::Orientation::Horizontal, SPACING);
        middle.append(&scroller);
        middle.append(&preview_pane);
        let hint = gtk::Label::new(None);
        hint.set_wrap(true);
        hint.set_xalign(0.0);
        hint.add_css_class("dim-label");
        let content = gtk::Box::new(gtk::Orientation::Vertical, SPACING);
        content.set_margin_top(SPACING);
        content.set_margin_bottom(SPACING);
        content.set_margin_start(SPACING);
        content.set_margin_end(SPACING);
        content.append(&entry);
        content.append(&middle);
        content.append(&hint);
        window.set_child(Some(&content));
        let popup = Self {
            window,
            entry,
            list,
            scroller,
            hint,
            empty,
            picture,
            preview,
            thumbnails: RefCell::default(),
        };
        popup.set_strings(strings);
        popup
    }

    /// Shows the texts of the current language.
    pub(crate) fn set_strings(&self, strings: &Strings) {
        self.window.set_title(Some(strings.app_name));
        self.entry
            .set_placeholder_text(Some(strings.search_placeholder));
        self.hint.set_text(strings.hints);
        self.empty.set_text(strings.empty);
    }

    /// Shows `text` under the list (the keys, or what just happened).
    pub(crate) fn set_hint(&self, text: &str) {
        self.hint.set_text(text);
    }

    /// Whether the window is on screen.
    pub(crate) fn is_visible(&self) -> bool {
        self.window.is_visible()
    }

    /// Shows the window with an empty search, taking the focus (`time` is the key press that
    /// asked for it, so the window manager lets it come to the front).
    pub(crate) fn show(&self, time: u32) {
        self.entry.set_text("");
        if time == 0 {
            self.window.present();
        } else {
            #[allow(deprecated, reason = "the only way to pass the shortcut's time on X11")]
            self.window.present_with_time(time);
        }
        self.entry.grab_focus();
    }

    /// Hides the window.
    pub(crate) fn hide(&self) {
        self.window.set_visible(false);
    }

    /// Lists `rows` and selects row `selected`. Image rows get a thumbnail later, from
    /// [`Self::set_thumbnail`].
    pub(crate) fn set_rows(&self, rows: &[Row], selected: Option<usize>) {
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        let mut thumbnails = HashMap::new();
        for row in rows {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, SPACING);
            line.set_margin_top(SPACING / 2);
            line.set_margin_bottom(SPACING / 2);
            line.set_margin_start(SPACING / 2);
            if let Some(id) = &row.image {
                let thumbnail = gtk::Image::from_icon_name("image-x-generic");
                thumbnail.set_pixel_size(THUMBNAIL_SIDE);
                line.append(&thumbnail);
                thumbnails.insert(id.clone(), thumbnail);
            }
            let label = gtk::Label::new(Some(&row.title));
            label.set_xalign(0.0);
            label.set_hexpand(true);
            label.set_ellipsize(pango::EllipsizeMode::End);
            label.set_single_line_mode(true);
            line.append(&label);
            self.list.append(&line);
        }
        *self.thumbnails.borrow_mut() = thumbnails;
        self.select(selected);
    }

    /// Shows `texture` as the thumbnail of item `id`; whether that item is listed.
    pub(crate) fn set_thumbnail(&self, id: &str, texture: &gdk::Texture) -> bool {
        let thumbnails = self.thumbnails.borrow();
        let Some(image) = thumbnails.get(id) else {
            return false;
        };
        image.set_paintable(Some(texture));
        true
    }

    /// Shows the selected row's text (or an image's size) beside the list.
    pub(crate) fn set_preview_text(&self, text: &str) {
        self.preview.set_text(text);
    }

    /// Shows the selected image larger above its size; `None` hides the picture.
    pub(crate) fn set_preview_picture(&self, texture: Option<&gdk::Texture>) {
        self.picture.set_paintable(texture);
        self.picture.set_visible(texture.is_some());
    }

    /// Selects row `selected` and scrolls it into view.
    pub(crate) fn select(&self, selected: Option<usize>) {
        let row = selected
            .and_then(|index| i32::try_from(index).ok())
            .and_then(|index| self.list.row_at_index(index));
        self.list.select_row(row.as_ref());
        if let Some(row) = row {
            self.scroll_to(&row);
        }
    }

    fn scroll_to(&self, row: &gtk::ListBoxRow) {
        let Some(bounds) = row.compute_bounds(&self.list) else {
            return;
        };
        let adjustment = self.scroller.vadjustment();
        let top = f64::from(bounds.y());
        let bottom = top + f64::from(bounds.height());
        if top < adjustment.value() {
            adjustment.set_value(top);
        } else if bottom > adjustment.value() + adjustment.page_size() {
            adjustment.set_value(bottom - adjustment.page_size());
        }
    }
}

/// The pane beside the list: the selected image, then the selected row's text, scrolling.
fn preview_pane() -> (gtk::ScrolledWindow, gtk::Picture, gtk::Label) {
    let picture = gtk::Picture::new();
    picture.set_can_shrink(true);
    picture.set_halign(gtk::Align::Start);
    picture.set_visible(false);
    let preview = gtk::Label::new(None);
    preview.set_wrap(true);
    preview.set_wrap_mode(pango::WrapMode::WordChar);
    preview.set_xalign(0.0);
    preview.set_yalign(0.0);
    preview.set_valign(gtk::Align::Start);
    let column = gtk::Box::new(gtk::Orientation::Vertical, SPACING);
    column.set_margin_start(SPACING / 2);
    column.set_margin_end(SPACING / 2);
    column.append(&picture);
    column.append(&preview);
    let pane = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .hexpand(true)
        .vexpand(true)
        .child(&column)
        .build();
    (pane, picture, preview)
}

/// A texture of decoded pixels, made on the main thread (decoding happens elsewhere).
pub(crate) fn texture(image: Rgba) -> Option<gdk::Texture> {
    let width = i32::try_from(image.width).ok()?;
    let height = i32::try_from(image.height).ok()?;
    let stride = usize::try_from(image.width).ok()?.checked_mul(RGBA)?;
    let texture = gdk::MemoryTexture::new(
        width,
        height,
        gdk::MemoryFormat::R8g8b8a8,
        &glib::Bytes::from_owned(image.pixels),
        stride,
    );
    Some(texture.upcast())
}
