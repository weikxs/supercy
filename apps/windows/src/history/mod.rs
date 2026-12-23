//! The history window's state and actions, without any window: what is listed for the search
//! (the history or a snippet group), which row is selected, and what choosing, pinning or
//! deleting does.

mod snippets;

use std::sync::Arc;

use cy_ffi::{
    ImageFormat, ItemKind, ItemSummary, PasteRepresentation, SavedAnnotation, SearchMode, Snippet,
    SupercyEngine,
};

use crate::input::Command;
use crate::paste::{self, Output};

/// Rows fetched at a time (a search shows the best ones).
pub const PAGE_SIZE: u32 = 200;
/// Rows moved by Page Up and Page Down.
pub const PAGE_ROWS: usize = 10;

/// What the window does after a command.
#[derive(Debug, PartialEq)]
pub enum Action {
    /// Nothing to do (no row, or nothing changed).
    Nothing,
    /// The selection moved.
    Moved,
    /// The rows changed (pinned, deleted).
    Reloaded,
    /// Close the window.
    Close,
    /// Put these formats on the clipboard, close, and paste when `paste` is true.
    Use(Choice),
    /// Pin this PNG image to the screen.
    PinImage(Vec<u8>),
    /// Copy the text in this PNG image.
    ReadImage(Vec<u8>),
    /// Annotate this PNG image.
    EditImage(Vec<u8>),
    /// Change the shapes of an image made in the editor (FR-11.15).
    EditSaved(SavedAnnotation),
    /// Stop recording copies from this app (its id and name).
    IgnoreApp {
        /// The app's id, as the ignore list holds it.
        id: String,
        /// Its name, to tell the user.
        name: String,
    },
    /// The selected text was added to the snippet group of this name.
    Added(String),
    /// The core refused; the message says why.
    Failed(String),
}

/// A chosen item, ready for the clipboard.
#[derive(Debug, PartialEq, Eq)]
pub struct Choice {
    /// The formats to write.
    pub outputs: Vec<Output>,
    /// Whether to paste into the app in front afterwards.
    pub paste: bool,
}

/// What the window lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// The clipboard history.
    History,
    /// A snippet group.
    Group {
        /// Its id.
        id: String,
        /// Its name.
        name: String,
    },
}

/// The listed history or snippets, and the selection.
pub struct History {
    engine: Arc<SupercyEngine>,
    query: String,
    items: Vec<ItemSummary>,
    source: Source,
    snippets: Vec<Snippet>,
    /// The name of the group made when text is added and there is none yet.
    default_group: String,
    selected: usize,
}

impl History {
    /// The history as the window opens: the newest items, the first one selected;
    /// `default_group` names the snippet group made when text is added and none exists.
    #[must_use]
    pub fn new(engine: Arc<SupercyEngine>, default_group: &str) -> Self {
        let mut history = Self {
            engine,
            query: String::new(),
            items: Vec::new(),
            source: Source::History,
            snippets: Vec::new(),
            default_group: default_group.to_owned(),
            selected: 0,
        };
        history.refresh();
        history
    }

    /// The listed rows.
    #[must_use]
    pub fn items(&self) -> &[ItemSummary] {
        &self.items
    }

    /// What is listed.
    #[must_use]
    pub fn source(&self) -> &Source {
        &self.source
    }

    /// How many rows are listed.
    #[must_use]
    pub fn row_count(&self) -> usize {
        match self.source {
            Source::History => self.items.len(),
            Source::Group { .. } => self.snippets.len(),
        }
    }

    /// The selected row, if there is one.
    #[must_use]
    pub fn selected(&self) -> Option<usize> {
        (self.selected < self.row_count()).then_some(self.selected)
    }

    /// Selects `row` (a click); rows past the end select the last one.
    pub fn select(&mut self, row: usize) {
        self.selected = row.min(self.row_count().saturating_sub(1));
    }

    /// Lists what matches `query` (everything when it is blank) and selects the first row.
    pub fn set_query(&mut self, query: &str) {
        if query != self.query {
            query.clone_into(&mut self.query);
            self.selected = 0;
            // A new search starts at its first row, not at the item selected before.
            self.items.clear();
            self.refresh();
        }
    }

    /// Reads the rows again for the current query. The selected item stays selected where it
    /// moved to (items synced from another device are listed above it, and Enter must still
    /// paste what the person sees selected); when it is gone, the selection stays in range.
    pub fn refresh(&mut self) {
        if let Source::Group { id, .. } = &self.source {
            let id = id.clone();
            self.load_snippets(&id);
            return;
        }
        self.snippets.clear();
        let kept = self.items.get(self.selected).map(|item| item.id.clone());
        let query = self.query.trim();
        let listed = if query.is_empty() {
            self.engine.list(None, 0, PAGE_SIZE)
        } else {
            let mode = self
                .engine
                .settings()
                .map_or(SearchMode::Fuzzy, |settings| settings.search_mode);
            self.engine.search(query.to_owned(), mode, None, PAGE_SIZE)
        };
        self.items = listed.unwrap_or_default();
        self.selected = kept
            .and_then(|id| self.items.iter().position(|item| item.id == id))
            .unwrap_or_else(|| self.selected.min(self.items.len().saturating_sub(1)));
    }

    /// Runs `command`; `now_ms` dates a use or a pin.
    pub fn apply(&mut self, command: Command, now_ms: u64) -> Action {
        match command {
            Command::Up => return self.move_by(-1),
            Command::Down => return self.move_by(1),
            Command::PageUp => return self.move_by(-isize::try_from(PAGE_ROWS).unwrap_or(1)),
            Command::PageDown => return self.move_by(isize::try_from(PAGE_ROWS).unwrap_or(1)),
            Command::Close => return Action::Close,
            Command::NextSource => return self.cycle_source(1),
            Command::PreviousSource => return self.cycle_source(-1),
            _ => {}
        }
        if matches!(self.source, Source::Group { .. }) {
            return self.apply_in_group(command);
        }
        match command {
            Command::Choose { plain, copy_only } => {
                self.choose(self.selected, plain, copy_only, now_ms)
            }
            Command::Number(number) => self.choose(number.saturating_sub(1), false, false, now_ms),
            Command::TogglePin => self.toggle_pin(now_ms),
            Command::PinToScreen => self
                .selected_png()
                .map_or(Action::Nothing, Action::PinImage),
            Command::CopyText => self
                .selected_png()
                .map_or(Action::Nothing, Action::ReadImage),
            Command::Edit => self.selected_annotation().map_or_else(
                || {
                    self.selected_png()
                        .map_or(Action::Nothing, Action::EditImage)
                },
                Action::EditSaved,
            ),
            Command::IgnoreSource => self.source_app(),
            Command::AddToSnippets => self.add_to_snippets(),
            Command::Delete => self.delete(),
            Command::Up
            | Command::Down
            | Command::PageUp
            | Command::PageDown
            | Command::Close
            | Command::NextSource
            | Command::PreviousSource => Action::Nothing,
        }
    }

    fn move_by(&mut self, offset: isize) -> Action {
        if self.row_count() == 0 {
            return Action::Nothing;
        }
        let last = self.row_count() - 1;
        let moved = self.selected.saturating_add_signed(offset).min(last);
        if moved == self.selected {
            return Action::Nothing;
        }
        self.selected = moved;
        Action::Moved
    }

    /// Chooses row `row`: its formats for the clipboard, and it counts as used.
    pub fn choose(&mut self, row: usize, plain: bool, copy_only: bool, now_ms: u64) -> Action {
        let Some(item) = self.items.get(row) else {
            return Action::Nothing;
        };
        let id = item.id.clone();
        let settings = self.engine.settings().ok();
        // Shift asks for the other of the two: plain when formatting is the default, and back.
        let plain = plain != settings.as_ref().is_some_and(|s| s.paste_plain_by_default);
        let paste = !copy_only && settings.as_ref().is_none_or(|s| s.paste_automatically);
        let representations = match self.engine.payload(id.clone()) {
            Ok(representations) => representations,
            Err(error) => return Action::Failed(error.to_string()),
        };
        let outputs = paste::outputs(&representations, plain);
        if outputs.is_empty() {
            return Action::Nothing;
        }
        // Being used moves it up the list next time; failing to note that does not stop the paste.
        let _ = self.engine.mark_used(id, now_ms);
        Action::Use(Choice { outputs, paste })
    }

    /// The selected image as PNG (to pin it or read its text); `None` for other kinds.
    fn selected_png(&self) -> Option<Vec<u8>> {
        let item = self.items.get(self.selected)?;
        if item.kind != ItemKind::Image {
            return None;
        }
        let representations = self.engine.payload(item.id.clone()).unwrap_or_default();
        representations
            .into_iter()
            .find_map(|representation| match representation {
                PasteRepresentation::Image {
                    format: ImageFormat::Png,
                    bytes,
                    ..
                } => Some(bytes),
                _ => None,
            })
    }

    /// The editor's source of the selected image, when it was made in the editor.
    fn selected_annotation(&self) -> Option<SavedAnnotation> {
        let item = self.items.get(self.selected)?;
        if item.kind != ItemKind::Image {
            return None;
        }
        self.engine.annotation(item.id.clone()).ok().flatten()
    }

    /// The app the selected item was copied from, to ignore it; nothing when it is not known.
    fn source_app(&self) -> Action {
        let Some(item) = self.items.get(self.selected) else {
            return Action::Nothing;
        };
        match &item.source_bundle_id {
            Some(id) => Action::IgnoreApp {
                id: id.clone(),
                name: item.source_name.clone().unwrap_or_else(|| id.clone()),
            },
            None => Action::Nothing,
        }
    }

    fn toggle_pin(&mut self, now_ms: u64) -> Action {
        let Some(item) = self.items.get(self.selected) else {
            return Action::Nothing;
        };
        let id = item.id.clone();
        if let Err(error) = self.engine.set_pinned(id.clone(), !item.pinned, now_ms) {
            return Action::Failed(error.to_string());
        }
        self.refresh();
        // The selection follows the item into or out of the pinned rows.
        self.selected = self
            .items
            .iter()
            .position(|listed| listed.id == id)
            .unwrap_or(self.selected);
        Action::Reloaded
    }

    fn delete(&mut self) -> Action {
        let Some(item) = self.items.get(self.selected) else {
            return Action::Nothing;
        };
        if let Err(error) = self.engine.delete(item.id.clone()) {
            return Action::Failed(error.to_string());
        }
        self.refresh();
        Action::Reloaded
    }
}

impl History {
    /// What the preview shows for the selected row: its text (at most `max_chars`, then an
    /// ellipsis), or an image's kind and size; empty when nothing is selected.
    #[must_use]
    pub fn preview(&self, max_chars: usize, image_word: &str) -> String {
        if let Source::Group { .. } = self.source {
            let text = self
                .selected()
                .and_then(|row| self.snippets.get(row))
                .map(|s| s.text.as_str());
            return cut(text.unwrap_or_default(), max_chars);
        }
        let Some(item) = self.selected().and_then(|row| self.items.get(row)) else {
            return String::new();
        };
        if item.kind == ItemKind::Image {
            return row_title(item, max_chars, image_word);
        }
        // Only the start of the text crosses over, one character more than shown so `cut` still
        // knows to add the ellipsis; file lists (named here) and failures read the whole item.
        let wanted = u32::try_from(max_chars.saturating_add(1)).unwrap_or(u32::MAX);
        if let Ok(Some(start)) = self.engine.preview_text(item.id.clone(), wanted) {
            return cut(&start, max_chars);
        }
        let text = self
            .engine
            .payload(item.id.clone())
            .ok()
            .and_then(|representations| paste::plain_text_of(&representations))
            .unwrap_or_else(|| item.preview.clone());
        cut(&text, max_chars)
    }

    /// The listed rows' titles: pinned items marked, snippets by title or first line.
    #[must_use]
    pub fn titles(&self, max_chars: usize, image_word: &str) -> Vec<String> {
        if let Source::Group { .. } = self.source {
            return self
                .snippets
                .iter()
                .map(|snippet| snippets::title(snippet, max_chars))
                .collect();
        }
        self.items
            .iter()
            .map(|item| {
                let title = row_title(item, max_chars, image_word);
                if item.pinned {
                    format!("{PIN_MARK}{title}")
                } else {
                    title
                }
            })
            .collect()
    }
}

/// A pinned row starts with this mark.
pub const PIN_MARK: &str = "★ ";

/// `text` cut to `max_chars` characters, with an ellipsis when something was cut.
fn cut(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let kept: String = text.chars().take(max_chars).collect();
    format!("{kept}…")
}

/// A row's title: the preview on one line, cut to `max_chars` with an ellipsis; an image's size.
#[must_use]
pub fn row_title(item: &ItemSummary, max_chars: usize, image_word: &str) -> String {
    if item.kind == ItemKind::Image {
        return match (item.image_width, item.image_height) {
            (Some(width), Some(height)) => format!("{image_word} {width}×{height}"),
            _ => image_word.to_owned(),
        };
    }
    let line: String = item
        .preview
        .chars()
        .map(|c| {
            if c.is_whitespace() || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect();
    let line = line.trim();
    if line.chars().count() <= max_chars {
        return line.to_owned();
    }
    let kept: String = line.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{}…", kept.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keystore::MemoryKeystore;
    use crate::snapshot::{self, Content, Format, cf};
    use crate::text;

    const NOW: u64 = 1_700_000_000_000;

    fn engine() -> (tempfile::TempDir, Arc<SupercyEngine>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_string_lossy().into_owned();
        let engine = SupercyEngine::open(path, Arc::new(MemoryKeystore::default()), NOW).unwrap();
        (dir, engine)
    }

    fn copy(engine: &SupercyEngine, words: &str, at: u64) {
        let formats = vec![(
            Format {
                id: cf::UNICODE_TEXT,
                name: None,
            },
            Content::Data(text::to_utf16le(words)),
        )];
        engine
            .ingest(snapshot::snapshot(formats, None, at))
            .unwrap();
    }

    fn previews(history: &History) -> Vec<&str> {
        history
            .items()
            .iter()
            .map(|item| item.preview.as_str())
            .collect()
    }

    #[test]
    fn copies_are_listed_newest_first_and_searched() {
        let (_dir, engine) = engine();
        copy(&engine, "first note", NOW);
        copy(&engine, "second 会议", NOW + 1);
        let mut history = History::new(engine, "Snippets");
        assert_eq!(previews(&history), ["second 会议", "first note"]);
        history.set_query("first");
        assert_eq!(previews(&history), ["first note"]);
        history.set_query("  ");
        assert_eq!(history.items().len(), 2);
    }

    #[test]
    fn arrows_stop_at_the_ends() {
        let (_dir, engine) = engine();
        for n in 0..3 {
            copy(&engine, &format!("item {n}"), NOW + n);
        }
        let mut history = History::new(engine, "Snippets");
        assert_eq!(history.apply(Command::Up, NOW), Action::Nothing);
        assert_eq!(history.apply(Command::PageDown, NOW), Action::Moved);
        assert_eq!(history.selected(), Some(2));
        assert_eq!(history.apply(Command::Down, NOW), Action::Nothing);
        history.select(99);
        assert_eq!(history.selected(), Some(2));
        assert_eq!(history.apply(Command::Close, NOW), Action::Close);
    }

    #[test]
    fn choosing_gives_the_formats_and_counts_as_a_use() {
        let (_dir, engine) = engine();
        copy(&engine, "older", NOW);
        copy(&engine, "newer", NOW + 1);
        let mut history = History::new(Arc::clone(&engine), "Snippets");
        let Action::Use(choice) = history.apply(Command::Number(2), NOW + 5) else {
            panic!("a choice")
        };
        assert!(choice.paste);
        assert_eq!(text::from_utf16le(&choice.outputs[0].data), "older");
        history.refresh();
        assert_eq!(
            previews(&history),
            ["older", "newer"],
            "a used item moves up"
        );
        let Action::Use(copied) = history.apply(
            Command::Choose {
                plain: true,
                copy_only: true,
            },
            NOW + 6,
        ) else {
            panic!("a choice")
        };
        assert!(!copied.paste);
        assert_eq!(history.apply(Command::Number(9), NOW), Action::Nothing);
    }

    #[test]
    fn pinning_keeps_the_item_selected_and_delete_removes_it() {
        let (_dir, engine) = engine();
        copy(&engine, "keep me", NOW);
        copy(&engine, "newest", NOW + 1);
        let mut history = History::new(engine, "Snippets");
        history.select(1);
        assert_eq!(history.apply(Command::TogglePin, NOW + 2), Action::Reloaded);
        let selected = history.selected().unwrap();
        assert_eq!(history.items()[selected].preview, "keep me");
        assert!(history.items()[selected].pinned);
        assert_eq!(history.apply(Command::Delete, NOW + 3), Action::Reloaded);
        assert_eq!(previews(&history).len(), 1);
    }

    #[test]
    fn the_selected_item_stays_selected_when_new_items_arrive() {
        let (_dir, engine) = engine();
        copy(&engine, "older", NOW);
        copy(&engine, "chosen", NOW + 1);
        copy(&engine, "newest", NOW + 2);
        let mut history = History::new(Arc::clone(&engine), "Snippets");
        history.select(1);
        copy(&engine, "arrived 1", NOW + 3);
        copy(&engine, "arrived 2", NOW + 4);
        history.refresh();
        let selected = history.selected().unwrap();
        assert_eq!(history.items()[selected].preview, "chosen");
        assert_eq!(selected, 3);

        history.set_query("o");
        assert_eq!(
            history.selected(),
            Some(0),
            "a new search starts at the top"
        );
    }

    #[test]
    fn an_empty_history_does_nothing() {
        let (_dir, engine) = engine();
        let mut history = History::new(engine, "Snippets");
        assert_eq!(history.selected(), None);
        for command in [
            Command::Down,
            Command::Choose {
                plain: false,
                copy_only: false,
            },
            Command::TogglePin,
            Command::Delete,
        ] {
            assert_eq!(history.apply(command, NOW), Action::Nothing);
        }
    }

    #[test]
    fn the_preview_shows_the_whole_text_of_the_selected_row() {
        let (_dir, engine) = engine();
        copy(&engine, "first line\nsecond line", NOW);
        let mut history = History::new(engine, "Snippets");
        assert_eq!(history.preview(100, "Image"), "first line\nsecond line");
        assert_eq!(history.preview(5, "Image"), "first…");
        assert_eq!(history.preview(22, "Image"), "first line\nsecond line");
        assert_eq!(history.preview(21, "Image"), "first line\nsecond lin…");
        history.set_query("nothing like this");
        assert_eq!(history.preview(100, "Image"), "");
    }

    #[test]
    fn the_preview_cuts_chinese_text_between_characters() {
        let (_dir, engine) = engine();
        copy(&engine, "会议纪要：下周一发布", NOW);
        let history = History::new(engine, "Snippets");
        assert_eq!(history.preview(4, "Image"), "会议纪要…");
        assert_eq!(history.preview(10, "Image"), "会议纪要：下周一发布");
    }

    #[test]
    fn images_can_be_pinned_to_the_screen_and_text_cannot() {
        let (_dir, engine) = engine();
        let png = crate::image::encode_png(&crate::image::Rgba {
            width: 4,
            height: 4,
            pixels: vec![50; 64],
        })
        .unwrap();
        let formats = vec![(
            Format {
                id: 0xC100,
                name: Some("PNG".to_owned()),
            },
            Content::Data(png.clone()),
        )];
        engine
            .ingest(snapshot::snapshot(formats, None, NOW))
            .unwrap();
        copy(&engine, "text", NOW + 1);
        let mut history = History::new(engine, "Snippets");
        assert_eq!(
            history.apply(Command::PinToScreen, NOW),
            Action::Nothing,
            "text is not pinned"
        );
        history.select(1);
        assert_eq!(
            history.apply(Command::PinToScreen, NOW),
            Action::PinImage(png.clone())
        );
        assert_eq!(
            history.apply(Command::CopyText, NOW),
            Action::ReadImage(png.clone())
        );
        assert_eq!(history.apply(Command::Edit, NOW), Action::EditImage(png));
    }

    #[test]
    fn an_edited_image_opens_with_its_shapes() {
        let (_dir, engine) = engine();
        let base = crate::image::encode_png(&crate::image::Rgba {
            width: 4,
            height: 4,
            pixels: vec![90; 64],
        })
        .unwrap();
        let document = cy_ffi::AnnotationDocument::from_png(base.clone(), 1.0).unwrap();
        let source = SavedAnnotation {
            base_png: base.clone(),
            scale: 1.0,
            document: document.save().unwrap(),
        };
        let edited = crate::image::encode_png(&crate::image::Rgba {
            width: 4,
            height: 4,
            pixels: vec![20; 64],
        })
        .unwrap();
        engine
            .ingest_image(
                cy_ffi::CapturedImage {
                    format: ImageFormat::Png,
                    bytes: edited,
                    width: 4,
                    height: 4,
                    thumbnail: None,
                    origin: cy_ffi::ImageOrigin::Edited,
                    annotation: Some(source.clone()),
                },
                NOW,
            )
            .unwrap();
        let mut history = History::new(engine, "Snippets");

        assert_eq!(history.apply(Command::Edit, NOW), Action::EditSaved(source));
    }

    #[test]
    fn the_source_app_of_an_item_can_be_ignored() {
        let (_dir, engine) = engine();
        let formats = vec![(
            Format {
                id: cf::UNICODE_TEXT,
                name: None,
            },
            Content::Data(text::to_utf16le("from notes")),
        )];
        let source = cy_ffi::SourceApp {
            bundle_id: "notes.exe".into(),
            name: "Notes".into(),
        };
        engine
            .ingest(snapshot::snapshot(formats, Some(source), NOW))
            .unwrap();
        copy(&engine, "from nowhere", NOW + 1);
        let mut history = History::new(engine, "Snippets");
        assert_eq!(
            history.apply(Command::IgnoreSource, NOW),
            Action::Nothing,
            "no source"
        );
        history.select(1);
        assert_eq!(
            history.apply(Command::IgnoreSource, NOW),
            Action::IgnoreApp {
                id: "notes.exe".into(),
                name: "Notes".into()
            }
        );
    }

    #[test]
    fn titles_are_one_line_and_cut() {
        let (_dir, engine) = engine();
        copy(&engine, "line one\r\nline\ttwo   ", NOW);
        let history = History::new(engine, "Snippets");
        let item = &history.items()[0];
        assert_eq!(row_title(item, 100, "Image"), "line one  line two");
        assert_eq!(row_title(item, 6, "Image"), "line…");
        let image = ItemSummary {
            kind: ItemKind::Image,
            image_width: Some(300),
            image_height: Some(200),
            ..item.clone()
        };
        assert_eq!(row_title(&image, 100, "图片"), "图片 300×200");
    }
}
