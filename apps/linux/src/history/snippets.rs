//! Snippet groups in the history window, as on Windows: switching what is listed, using and
//! deleting snippets, and adding the selected text to a group.

use cy_ffi::{PasteRepresentation, Snippet};

use super::{Action, Choice, History, PAGE_SIZE, Source, cut};
use crate::input::Command;
use crate::paste;

impl History {
    /// Reads the snippets of group `id` that match the query.
    pub(super) fn load_snippets(&mut self, id: &str) {
        let query = self.query.trim();
        let found = if query.is_empty() {
            self.engine.snippets(id.to_owned())
        } else {
            self.engine.search_snippets(
                query.to_owned(),
                self.search_mode(),
                Some(id.to_owned()),
                PAGE_SIZE,
            )
        };
        self.snippets = found.unwrap_or_default();
        self.items.clear();
        self.selected = self.selected.min(self.snippets.len().saturating_sub(1));
    }

    /// Lists the next (`step` 1) or previous (-1) of the history and the groups, in a ring.
    pub(super) fn cycle_source(&mut self, step: isize) -> Action {
        let groups = self.engine.snippet_groups().unwrap_or_default();
        let mut sources = vec![Source::History];
        sources.extend(groups.into_iter().map(|group| Source::Group {
            id: group.id,
            name: group.name,
        }));
        let current = sources
            .iter()
            .position(|source| *source == self.source)
            .unwrap_or(0);
        let count = sources.len().cast_signed();
        let next = (current.cast_signed() + step)
            .rem_euclid(count)
            .cast_unsigned();
        if next == current {
            return Action::Nothing;
        }
        self.source = sources.swap_remove(next);
        self.selected = 0;
        self.refresh();
        Action::Reloaded
    }

    /// Commands while a group is listed: paste or delete a snippet; history-only ones do nothing.
    pub(super) fn apply_in_group(&mut self, command: Command) -> Action {
        match command {
            Command::Choose { copy_only, .. } => self.use_snippet(self.selected, copy_only),
            Command::Number(number) => self.use_snippet(number.saturating_sub(1), false),
            Command::Delete => {
                let Some(snippet) = self.snippets.get(self.selected) else {
                    return Action::Nothing;
                };
                if let Err(error) = self.engine.delete_snippet(snippet.id.clone()) {
                    return Action::Failed(error.to_string());
                }
                self.refresh();
                Action::Reloaded
            }
            _ => Action::Nothing,
        }
    }

    /// The snippet of row `row` as plain text for the clipboard.
    pub(super) fn use_snippet(&self, row: usize, copy_only: bool) -> Action {
        let Some(snippet) = self.snippets.get(row) else {
            return Action::Nothing;
        };
        let settings = self.engine.settings().ok();
        let paste = !copy_only && settings.as_ref().is_none_or(|s| s.paste_automatically);
        let text = [PasteRepresentation::PlainText {
            text: snippet.text.clone(),
        }];
        Action::Use(Choice {
            outputs: paste::outputs(&text, true),
            paste,
        })
    }

    /// Adds the selected item's text to the first group, made first when there is none.
    pub(super) fn add_to_snippets(&mut self) -> Action {
        let Some(item) = self.items.get(self.selected) else {
            return Action::Nothing;
        };
        let text = self
            .engine
            .payload(item.id.clone())
            .ok()
            .and_then(|representations| paste::plain_text_of(&representations))
            .filter(|text| !text.trim().is_empty());
        let Some(text) = text else {
            return Action::Nothing;
        };
        let group = match self
            .engine
            .snippet_groups()
            .unwrap_or_default()
            .into_iter()
            .next()
        {
            Some(group) => (group.id, group.name),
            None => match self.engine.create_snippet_group(self.default_group.clone()) {
                Ok(id) => (id, self.default_group.clone()),
                Err(error) => return Action::Failed(error.to_string()),
            },
        };
        match self.engine.add_snippet(group.0, String::new(), text) {
            Ok(_) => Action::Added(group.1),
            Err(error) => Action::Failed(error.to_string()),
        }
    }

    /// The listed group's name, or `None` for the history.
    #[must_use]
    pub fn source_name(&self) -> Option<&str> {
        match &self.source {
            Source::History => None,
            Source::Group { name, .. } => Some(name),
        }
    }
}

/// A snippet's row title: its title, or the first line of its text.
pub(super) fn title(snippet: &Snippet, max_chars: usize) -> String {
    if !snippet.title.trim().is_empty() {
        return cut(snippet.title.trim(), max_chars);
    }
    let line = snippet
        .text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    cut(line, max_chars)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::capture::{Content, snapshot};
    use crate::keystore::MemoryKeystore;

    const NOW: u64 = 1_700_000_000_000;

    fn history_with(copies: &[&str]) -> (tempfile::TempDir, History) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_string_lossy().into_owned();
        let engine =
            cy_ffi::SupercyEngine::open(path, Arc::new(MemoryKeystore::default()), NOW).unwrap();
        for (offset, words) in copies.iter().enumerate() {
            let targets = vec![(
                "UTF8_STRING".to_owned(),
                Content::Data(words.as_bytes().to_vec()),
            )];
            let at = NOW + u64::try_from(offset).unwrap();
            engine.ingest(snapshot(targets, None, at)).unwrap();
        }
        (dir, History::new(engine, "常用片段"))
    }

    #[test]
    fn adding_text_makes_the_first_group_and_lists_it_with_the_brackets() {
        let (_dir, mut history) = history_with(&["Thank you, will do.\nBest"]);
        assert_eq!(
            history.apply(Command::AddToSnippets, NOW),
            Action::Added("常用片段".to_owned())
        );
        assert_eq!(history.apply(Command::NextSource, NOW), Action::Reloaded);
        assert_eq!(history.source_name(), Some("常用片段"));
        assert_eq!(history.titles(100, "Image"), ["Thank you, will do."]);
        assert_eq!(history.preview(100, "Image"), "Thank you, will do.\nBest");
        assert_eq!(history.row_images(), [None], "snippets have no pictures");
        assert_eq!(
            history.apply(Command::PreviousSource, NOW),
            Action::Reloaded
        );
        assert_eq!(history.source(), &Source::History);
        assert_eq!(
            history.apply(Command::PreviousSource, NOW),
            Action::Reloaded,
            "the ring wraps"
        );
        assert_eq!(history.source_name(), Some("常用片段"));
    }

    #[test]
    fn adding_again_goes_to_the_same_group() {
        let (_dir, mut history) = history_with(&["one", "two"]);
        history.apply(Command::AddToSnippets, NOW);
        history.select(1);
        assert_eq!(
            history.apply(Command::AddToSnippets, NOW),
            Action::Added("常用片段".to_owned())
        );
        history.apply(Command::NextSource, NOW);
        assert_eq!(history.row_count(), 2);
        assert_eq!(
            history.apply(Command::NextSource, NOW),
            Action::Reloaded,
            "back to the history"
        );
        assert_eq!(history.source(), &Source::History);
    }

    #[test]
    fn snippets_paste_as_text_are_searched_and_deleted() {
        let (_dir, mut history) = history_with(&["meeting moved to Friday", "invoice sent"]);
        history.select(0);
        history.apply(Command::AddToSnippets, NOW);
        history.select(1);
        history.apply(Command::AddToSnippets, NOW);
        history.apply(Command::NextSource, NOW);
        assert_eq!(history.row_count(), 2);
        history.set_query("meeting");
        assert_eq!(history.row_count(), 1);
        let Action::Use(choice) = history.apply(
            Command::Choose {
                plain: false,
                copy_only: true,
            },
            NOW,
        ) else {
            panic!("a snippet is used")
        };
        assert!(!choice.paste);
        assert_eq!(choice.outputs[0].mime, paste::TEXT);
        assert_eq!(choice.outputs[0].data, b"meeting moved to Friday");
        let Action::Use(clicked) = history.choose(0, false, false, NOW) else {
            panic!("a click uses the snippet too")
        };
        assert!(clicked.paste);
        assert_eq!(
            history.apply(Command::TogglePin, NOW),
            Action::Nothing,
            "history only"
        );
        assert_eq!(history.apply(Command::IgnoreSource, NOW), Action::Nothing);
        assert_eq!(history.apply(Command::Delete, NOW), Action::Reloaded);
        assert_eq!(history.row_count(), 0);
        assert_eq!(history.apply(Command::Number(1), NOW), Action::Nothing);
    }

    #[test]
    fn with_no_groups_the_brackets_stay_on_the_history() {
        let (_dir, mut history) = history_with(&["x"]);
        assert_eq!(history.apply(Command::NextSource, NOW), Action::Nothing);
        assert_eq!(history.source_name(), None);
    }

    #[test]
    fn blank_text_is_not_added() {
        let (_dir, mut history) = history_with(&["   "]);
        assert_eq!(history.apply(Command::AddToSnippets, NOW), Action::Nothing);
        assert_eq!(history.apply(Command::NextSource, NOW), Action::Nothing);
    }

    #[test]
    fn titles_fall_back_to_the_first_line() {
        let snippet = |title: &str, text: &str| Snippet {
            id: "a".into(),
            group_id: "g".into(),
            title: title.into(),
            text: text.into(),
        };
        assert_eq!(title(&snippet("Address", "1 Demo Road"), 50), "Address");
        assert_eq!(title(&snippet("", "\r\n  first\r\nsecond"), 50), "first");
        assert_eq!(title(&snippet("", "abcdef"), 3), "abc…");
    }
}
