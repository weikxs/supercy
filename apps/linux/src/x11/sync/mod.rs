//! Sync's GTK side: the devices and pairing windows, the network watch, and small helpers the
//! windows share. They only show things and report clicks; the app decides what they do.

pub(crate) mod devices;
pub(crate) mod networks;
pub(crate) mod pairing;

use gtk4 as gtk;
use gtk4::prelude::*;

/// Space around and between the parts, in pixels.
pub(crate) const SPACING: i32 = 8;

/// A vertical box with the window margins.
pub(crate) fn column() -> gtk::Box {
    let content = gtk::Box::new(gtk::Orientation::Vertical, SPACING);
    content.set_margin_top(SPACING * 2);
    content.set_margin_bottom(SPACING * 2);
    content.set_margin_start(SPACING * 2);
    content.set_margin_end(SPACING * 2);
    content
}

/// A horizontal row of widgets.
pub(crate) fn row(widgets: &[&gtk::Widget]) -> gtk::Box {
    let line = gtk::Box::new(gtk::Orientation::Horizontal, SPACING);
    for widget in widgets {
        line.append(*widget);
    }
    line
}

/// A label that wraps, aligned left.
pub(crate) fn text(value: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(value));
    label.set_wrap(true);
    label.set_xalign(0.0);
    label
}

/// Replaces the rows of `list` with one label each; `empty` is shown when there are none, and
/// the row at `selected` is selected (which emits the list's `row-selected`).
pub(crate) fn fill_list(
    list: &gtk::ListBox,
    rows: &[String],
    empty: &str,
    selected: Option<usize>,
) {
    while let Some(old) = list.row_at_index(0) {
        list.remove(&old);
    }
    let placeholder = text(empty);
    placeholder.add_css_class("dim-label");
    placeholder.set_margin_top(SPACING);
    placeholder.set_margin_start(SPACING);
    list.set_placeholder(Some(&placeholder));
    for value in rows {
        let label = text(value);
        label.set_margin_top(SPACING / 2);
        label.set_margin_bottom(SPACING / 2);
        list.append(&label);
    }
    let row = selected
        .and_then(|index| i32::try_from(index).ok())
        .and_then(|index| list.row_at_index(index));
    list.select_row(row.as_ref());
}

/// The index of the selected row of `list`.
pub(crate) fn selection(list: &gtk::ListBox) -> Option<usize> {
    list.selected_row()
        .and_then(|row| usize::try_from(row.index()).ok())
}

/// A list in a scrolled frame `height` pixels high.
pub(crate) fn scrolled(list: &gtk::ListBox, height: i32) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .min_content_height(height)
        .has_frame(true)
        .child(list)
        .build()
}
