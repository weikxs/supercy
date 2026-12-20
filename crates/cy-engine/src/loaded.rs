//! The in-memory state built when the history is opened: the search index and the summaries.

use std::borrow::Cow;
use std::collections::HashMap;

use cy_model::{Hlc, ItemId};
use cy_search::{IndexDoc, SearchIndex};
use cy_store::{ListEntry, Store};

use crate::{EngineError, ItemSummary};

/// The in-memory state built from storage one item at a time from its list entry (never its
/// body): only the index entry and the summary of each item are kept.
pub(crate) struct Loaded {
    pub(crate) index: SearchIndex,
    pub(crate) summaries: HashMap<ItemId, ItemSummary>,
    pub(crate) newest: Option<Hlc>,
    pub(crate) unreadable: usize,
}

impl Loaded {
    fn empty() -> Self {
        Self {
            index: SearchIndex::new(),
            summaries: HashMap::new(),
            newest: None,
            unreadable: 0,
        }
    }

    pub(crate) fn from_store(store: &Store) -> Result<Self, EngineError> {
        let mut loaded = Self::empty();
        store.for_each_entry(|read| match read {
            Ok(entry) => loaded.add(entry),
            Err(_) => loaded.unreadable += 1,
        })?;
        Ok(loaded)
    }

    fn add(&mut self, entry: ListEntry) {
        self.index.push(&index_doc(&entry));
        self.newest = self.newest.max(Some(entry.last_used));
        let id = entry.id;
        self.summaries.insert(id, ItemSummary::of_entry(entry));
    }
}

/// The index document of a list entry; equal to [`IndexDoc::from_item`] of the stored item, but
/// for its text, which folds to the same index text.
fn index_doc(entry: &ListEntry) -> IndexDoc<'_> {
    IndexDoc {
        id: entry.id,
        kind: entry.kind,
        pinned: entry.pinned,
        pinned_at: entry.pinned_at,
        last_used: entry.last_used,
        first_copied_ms: entry.first_copied_ms,
        copy_count: entry.copy_count,
        text: Cow::Borrowed(entry.search_text.expose()),
    }
}

#[cfg(test)]
#[path = "loaded_tests.rs"]
mod tests;
