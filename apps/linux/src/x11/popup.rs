//! The history window: a search field over the list, and the keys under it. It only shows;
//! the app connects its signals to the history state.

use gtk4 as gtk;
use gtk4::pango;
use gtk4::prelude::*;

use crate::strings::Strings;

/// The window's size, in pixels.
const WIDTH: i32 = 600;
const HEIGHT: i32 = 460;
/// Space around and between the parts, in pixels.
const SPACING: i32 = 8;

/// The history window's widgets.
pub(crate) struct Popup {
    pub(crate) window: gtk::Window,
    pub(crate) entry: gtk::SearchEntry,
    pub(crate) list: gtk::ListBox,
    scroller: gtk::ScrolledWindow,
    hint: gtk::Label,
    empty: gtk::Label,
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
            .child(&list)
            .build();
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
        content.append(&scroller);
        content.append(&hint);
        window.set_child(Some(&content));
        let popup = Self {
            window,
            entry,
            list,
            scroller,
            hint,
            empty,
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

    /// Lists `titles` and selects row `selected`.
    pub(crate) fn set_rows(&self, titles: &[String], selected: Option<usize>) {
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        for title in titles {
            let label = gtk::Label::new(Some(title));
            label.set_xalign(0.0);
            label.set_ellipsize(pango::EllipsizeMode::End);
            label.set_single_line_mode(true);
            label.set_margin_top(SPACING / 2);
            label.set_margin_bottom(SPACING / 2);
            label.set_margin_start(SPACING / 2);
            self.list.append(&label);
        }
        self.select(selected);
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
