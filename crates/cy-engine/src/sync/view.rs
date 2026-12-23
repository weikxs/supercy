//! The history as the merge reads it ([`LocalView`]), over the store and the in-memory summaries.
//!
//! An id names a local item (shown or soft-deleted), a tombstone (a deleted item whose content is
//! gone), or another device's id for one of those (an alias). The merge's reads cannot fail, so a
//! storage failure is kept and reported once the merge is done ([`StoreView::finish`]); the
//! instructions are not applied then.

use std::cell::RefCell;
use std::collections::HashMap;

use cy_model::{Fingerprint, Hlc, ItemId, Representation};
use cy_store::{Space, Store, SyncRow};
use cy_sync::{ItemState, LocalEntry, LocalView, Pending, PinState};

use super::WATERMARK_KEY;
use super::codec::{Tombstone, read_alias, read_pending, read_tombstone};
use crate::{EngineError, ItemSummary};

/// What an id names locally.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Local {
    /// A stored item.
    Item(SyncRow),
    /// A deleted item whose content is gone.
    Tomb(Tombstone),
}

impl Local {
    pub(crate) fn entry(&self) -> LocalEntry {
        match self {
            Self::Item(row) => LocalEntry {
                id: row.id,
                fingerprint: row.fingerprint,
                state: row_state(row),
                has_content: true,
            },
            Self::Tomb(tomb) => LocalEntry {
                id: tomb.id,
                fingerprint: tomb.fingerprint,
                state: tomb.state,
                has_content: false,
            },
        }
    }
}

/// The sync state of a stored item.
pub(crate) fn row_state(row: &SyncRow) -> ItemState {
    ItemState {
        last_used: row.last_used,
        deleted_at: row.deleted_at,
        pin: row.pin_at.map(|at| PinState {
            at,
            pinned: row.pinned,
        }),
    }
}

/// The local item or tombstone `id` names: its own id, or an alias.
pub(crate) fn resolve(store: &Store, id: ItemId) -> Result<Option<Local>, EngineError> {
    if let Some(found) = direct(store, id)? {
        return Ok(Some(found));
    }
    match store.record(Space::Alias, &store.blind(id.as_bytes()))? {
        Some(value) => direct(store, read_alias(&value)?),
        None => Ok(None),
    }
}

fn direct(store: &Store, id: ItemId) -> Result<Option<Local>, EngineError> {
    if let Some(row) = store.sync_row(id)? {
        return Ok(Some(Local::Item(row)));
    }
    store
        .record(Space::Tombstone, &store.blind(id.as_bytes()))?
        .map(|value| read_tombstone(&value).map(Local::Tomb))
        .transpose()
}

/// The history's clear watermark.
pub(crate) fn clear_watermark(store: &Store) -> Result<Option<Hlc>, EngineError> {
    Ok(store
        .read_meta(WATERMARK_KEY)?
        .and_then(|bytes| Hlc::from_bytes(bytes.expose())))
}

/// [`LocalView`] over the store.
pub(crate) struct StoreView<'a> {
    store: &'a Store,
    summaries: &'a HashMap<ItemId, ItemSummary>,
    error: RefCell<Option<EngineError>>,
}

impl<'a> StoreView<'a> {
    pub(crate) fn new(store: &'a Store, summaries: &'a HashMap<ItemId, ItemSummary>) -> Self {
        Self {
            store,
            summaries,
            error: RefCell::new(None),
        }
    }

    /// The first storage failure seen while the merge read the history, if any.
    pub(crate) fn finish(self) -> Result<(), EngineError> {
        self.error.into_inner().map_or(Ok(()), Err)
    }

    fn keep<T>(&self, result: Result<T, EngineError>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                let mut first = self.error.borrow_mut();
                if first.is_none() {
                    *first = Some(error);
                }
                None
            }
        }
    }
}

impl LocalView for StoreView<'_> {
    fn entry(&self, id: ItemId) -> Option<LocalEntry> {
        self.keep(resolve(self.store, id))
            .flatten()
            .map(|local| local.entry())
    }

    fn find_by_fingerprint(&self, fingerprint: &Fingerprint) -> Option<LocalEntry> {
        // Only stored items: content that was deleted here and copied again elsewhere comes back
        // as a new item rather than reviving a tombstone without content.
        self.keep(
            self.store
                .sync_row_by_fingerprint(fingerprint)
                .map_err(EngineError::from),
        )
        .flatten()
        .map(|row| Local::Item(row).entry())
    }

    fn fingerprint(&self, reps: &[Representation]) -> Option<Fingerprint> {
        Fingerprint::of(self.store.fingerprint_key(), reps)
    }

    fn pending(&self, id: ItemId) -> Pending {
        let read = self
            .store
            .record(Space::Pending, &self.store.blind(id.as_bytes()))
            .map_err(EngineError::from)
            .and_then(|value| value.map(|value| read_pending(&value)).transpose());
        self.keep(read).flatten().unwrap_or_default()
    }

    fn is_evicted(&self, id: ItemId) -> bool {
        let read = self
            .store
            .record(Space::Evicted, &self.store.blind(id.as_bytes()))
            .map_err(EngineError::from);
        self.keep(read).flatten().is_some()
    }

    fn clear_watermark(&self) -> Option<Hlc> {
        self.keep(clear_watermark(self.store)).flatten()
    }

    fn pinned_count(&self) -> usize {
        self.summaries.values().filter(|s| s.pinned).count()
    }

    fn visible_unpinned_at_or_below(&self, watermark: Hlc) -> Vec<ItemId> {
        self.summaries
            .values()
            .filter(|s| !s.pinned && s.last_used <= watermark)
            .map(|s| s.id)
            .collect()
    }
}
