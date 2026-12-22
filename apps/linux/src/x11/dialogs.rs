//! Small message windows: a notice, a question, the error that stops the app.

use std::cell::Cell;
use std::rc::Rc;

use gtk4 as gtk;
use gtk4::glib;
use gtk4::prelude::*;

/// Space around and between the parts, in pixels.
const MARGIN: i32 = 18;
/// Width of the text, in characters.
const TEXT_WIDTH: i32 = 56;

/// Shows `message` with `buttons` (the last one is the default answer); `on_choice` gets the
/// index of the button clicked, or of the last one when the window is closed.
pub(crate) fn show(
    application: &gtk::Application,
    title: &str,
    message: &str,
    buttons: &[&str],
    on_choice: impl Fn(usize) + 'static,
) {
    let window = gtk::Window::builder()
        .application(application)
        .title(title)
        .resizable(false)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, MARGIN);
    content.set_margin_top(MARGIN);
    content.set_margin_bottom(MARGIN);
    content.set_margin_start(MARGIN);
    content.set_margin_end(MARGIN);
    let label = gtk::Label::new(Some(message));
    label.set_wrap(true);
    label.set_max_width_chars(TEXT_WIDTH);
    label.set_xalign(0.0);
    label.set_selectable(true);
    content.append(&label);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, MARGIN / 2);
    row.set_halign(gtk::Align::End);
    let on_choice: Rc<dyn Fn(usize)> = Rc::new(on_choice);
    let answered = Rc::new(Cell::new(false));
    let default_answer = buttons.len().saturating_sub(1);
    for (index, text) in buttons.iter().enumerate() {
        let button = gtk::Button::with_label(text);
        let window = window.downgrade();
        let on_choice = Rc::clone(&on_choice);
        let answered = Rc::clone(&answered);
        button.connect_clicked(move |_| {
            answered.set(true);
            on_choice(index);
            if let Some(window) = window.upgrade() {
                window.close();
            }
        });
        row.append(&button);
    }
    content.append(&row);
    window.set_child(Some(&content));
    window.connect_close_request(move |_| {
        if !answered.replace(true) {
            on_choice(default_answer);
        }
        glib::Propagation::Proceed
    });
    window.present();
}
