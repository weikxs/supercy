//! Reading the history: the list, search and paste payloads.

use cy_model::{ItemId, RepKind, Representation};
use cy_search::{MatchMode, Query, highlight};

use crate::{Engine, EngineError, ItemSummary};

impl Engine {
    /// Items in the list order of the settings (sort and pinned position), optionally of one
    /// kind.
    #[must_use]
    pub fn list(&self, kind: Option<RepKind>, offset: usize, limit: usize) -> Vec<ItemSummary> {
        self.summaries_of(
            self.index
                .list(kind, self.settings().list_order(), offset, limit),
        )
    }

    /// The best `limit` matches for `query`; an empty query lists the history.
    #[must_use]
    pub fn search(
        &self,
        query: &str,
        mode: MatchMode,
        kind: Option<RepKind>,
        limit: usize,
    ) -> Vec<ItemSummary> {
        let query = Query::parse(query, mode);
        let hits = self
            .index
            .search(&query, kind, self.settings().list_order(), limit);
        self.summaries_of(hits.into_iter().map(|hit| hit.id).collect())
            .into_iter()
            .map(|summary| ItemSummary {
                matches: highlight(&summary.preview, &query),
                ..summary
            })
            .collect()
    }

    /// Why `query` is not a valid regular expression in `mode`, if it is not (for the search
    /// field); `None` in the other modes.
    #[must_use]
    pub fn query_error(query: &str, mode: MatchMode) -> Option<String> {
        (mode == MatchMode::Regex)
            .then(|| Query::parse(query, mode).regex_error().map(str::to_owned))
            .flatten()
    }

    /// The full content of `id`, for pasting.
    ///
    /// # Errors
    ///
    /// [`EngineError::NotFound`] for an unknown id; storage failures.
    pub fn payload(&self, id: ItemId) -> Result<Vec<Representation>, EngineError> {
        Ok(self.store.get(id)?.ok_or(EngineError::NotFound)?.reps)
    }

    /// The start of the text the preview pane shows for `id`: the text of its first plain-text,
    /// rich-text (the plain form) or link form, images skipped, cut to at most `max_chars`
    /// characters (never inside one). `None` when the first such form is a file list, or there
    /// is none: the shells word those themselves.
    ///
    /// # Errors
    ///
    /// [`EngineError::NotFound`] for an unknown id; storage failures.
    pub fn preview_text(
        &self,
        id: ItemId,
        max_chars: usize,
    ) -> Result<Option<String>, EngineError> {
        let item = self.store.get(id)?.ok_or(EngineError::NotFound)?;
        let first = item
            .reps
            .iter()
            .find(|rep| !matches!(rep, Representation::Image { .. }));
        let text = match first {
            Some(
                Representation::PlainText(text) | Representation::RichText { plain: text, .. },
            ) => text.expose(),
            Some(Representation::Url { url, .. }) => url.expose(),
            _ => return Ok(None),
        };
        Ok(Some(leading_chars(text, max_chars)))
    }

    fn summaries_of(&self, ids: Vec<ItemId>) -> Vec<ItemSummary> {
        ids.into_iter()
            .filter_map(|id| self.summaries.get(&id).cloned())
            .collect()
    }
}

/// The first `max_chars` characters of `text`.
fn leading_chars(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((end, _)) => text[..end].to_owned(),
        None => text.to_owned(),
    }
}
