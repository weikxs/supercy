//! What the history window shows: the rows with their thumbnails, the key hints, the selected
//! row's preview with an image's larger picture, and the ignore list the window adds to.

use gtk4::gdk;

use super::{App, PREVIEW_CHARS, TITLE_CHARS};
use crate::tray::app_key;
use crate::x11::popup::Row;
use crate::x11::{hooks, log};

impl App {
    /// Lists the rows with their thumbnails (asking for the missing ones), the key hints
    /// (naming a listed snippet group) and the selected row's preview.
    pub(super) fn show_rows(&self) {
        let strings = self.strings.get();
        let wanted = {
            let history = self.history.borrow();
            let Some(history) = history.as_ref() else {
                return;
            };
            let images = history.row_images();
            let rows: Vec<Row> = history
                .titles(TITLE_CHARS, strings.image)
                .into_iter()
                .zip(images.iter().cloned())
                .map(|(title, image)| Row { title, image })
                .collect();
            self.popup.set_rows(&rows, history.selected());
            match history.source_name() {
                Some(group) => {
                    self.popup
                        .set_hint(&format!("{group} · {}", strings.snippet_hints));
                    hooks::note(&format!("listed {group} {}", history.row_count()));
                }
                None => self.popup.set_hint(strings.hints),
            }
            hooks::note(&format!("rows {}", history.row_count()));
            let mut thumbnails = self.thumbnails.borrow_mut();
            for id in images.iter().flatten() {
                if let Some(texture) = thumbnails.get(id) {
                    self.popup.set_thumbnail(id, texture);
                }
            }
            thumbnails.wanted(images.iter().flatten().map(String::as_str))
        };
        for id in wanted {
            self.pictures.thumbnail(id);
        }
        self.show_preview();
    }

    /// Shows the selected row's text beside the list, and asks for an image's larger picture.
    pub(super) fn show_preview(&self) {
        let (text, image) = {
            let history = self.history.borrow();
            let Some(history) = history.as_ref() else {
                return;
            };
            let text = history.preview(PREVIEW_CHARS, self.strings.get().image);
            (text, history.selected_image())
        };
        self.popup.set_preview_text(&text);
        if *self.previewed.borrow() == image {
            return;
        }
        self.popup.set_preview_picture(None);
        if let Some(id) = &image {
            self.pictures.preview(id.clone());
        }
        *self.previewed.borrow_mut() = image;
    }

    /// Keeps a decoded thumbnail and shows it in its row, if the row is still listed.
    pub(super) fn show_thumbnail(&self, id: &str, texture: Option<gdk::Texture>) {
        if let Some(texture) = &texture
            && self.popup.set_thumbnail(id, texture)
        {
            hooks::note("thumbnail");
        }
        self.thumbnails.borrow_mut().insert(id, texture);
    }

    /// Shows the larger picture of the selected image, unless the selection moved on.
    pub(super) fn show_preview_picture(&self, id: &str, texture: Option<&gdk::Texture>) {
        if self.previewed.borrow().as_deref() != Some(id) || !self.popup.is_visible() {
            return;
        }
        self.popup.set_preview_picture(texture);
        if texture.is_some() {
            hooks::note("preview image");
        }
    }

    /// Adds app `id` to the ignore list; whether it was saved.
    pub(super) fn ignore_app(&self, id: String) -> bool {
        let Ok(mut settings) = self.engine.settings() else {
            return false;
        };
        if !settings.ignored_apps.contains(&id) {
            settings.ignored_apps.push(id);
        }
        match self.engine.update_settings(settings) {
            Ok(_) => true,
            Err(error) => {
                log(&format!("the ignore list was not saved: {error}"));
                false
            }
        }
    }

    /// Records the copies of the ignored app with [`app_key`] `key` again; nothing when no app
    /// in the list has it any more.
    pub(super) fn record_again(&self, key: u32) {
        let Ok(mut settings) = self.engine.settings() else {
            return;
        };
        let Some(index) = settings
            .ignored_apps
            .iter()
            .position(|app| app_key(app) == key)
        else {
            return;
        };
        settings.ignored_apps.remove(index);
        if let Err(error) = self.engine.update_settings(settings) {
            log(&format!("the ignore list was not saved: {error}"));
        }
    }
}
