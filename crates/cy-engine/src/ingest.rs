//! Taking in a clipboard snapshot: the pause gate, the filter, and storing what is kept.

use cy_filter::{Capture, DropReason, FilterDecision, decide};
use cy_model::{ClipboardSnapshot, Fingerprint, Hlc, Item, ItemId};

use crate::pause::Gate;
use crate::persist::new_id;
use crate::{Engine, EngineError};

/// What happened to a snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IngestOutcome {
    /// A new item was stored; `evicted` items were removed by the limits.
    Stored {
        /// The new item.
        id: ItemId,
        /// Items removed to stay within the limits.
        evicted: Vec<ItemId>,
    },
    /// The content was already in the history; that item moved to the top.
    Updated {
        /// The existing item.
        id: ItemId,
    },
    /// Nothing was kept.
    Dropped {
        /// Why.
        reason: DropReason,
    },
    /// Recording is paused; nothing was read.
    Paused,
    /// This copy was skipped on request ("ignore the next copy").
    Skipped,
}

/// The result of [`Engine::ingest`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IngestReport {
    /// What happened.
    pub outcome: IngestOutcome,
    /// When the shell should call [`Engine::tick`] next, if ever.
    pub next_tick_ms: Option<u64>,
}

impl Engine {
    /// Filters `snapshot` and stores what is kept: a new item, or the existing item with the
    /// same content moved to the top.
    ///
    /// # Errors
    ///
    /// Storage failures; the history is unchanged then.
    pub fn ingest(&mut self, snapshot: &ClipboardSnapshot) -> Result<IngestReport, EngineError> {
        let now_ms = snapshot.captured_at_ms;
        let (pause, gate) = self.pause.gate(now_ms);
        self.pause = pause;
        let outcome = match gate {
            Gate::Paused => IngestOutcome::Paused,
            Gate::Skipped => IngestOutcome::Skipped,
            Gate::Record => match decide(snapshot, &self.policy) {
                FilterDecision::Drop(reason) => IngestOutcome::Dropped { reason },
                FilterDecision::Keep(capture) => self.keep(capture, now_ms)?,
            },
        };
        self.keep_thumbnail(snapshot, &outcome)?;
        Ok(IngestReport {
            outcome,
            next_tick_ms: self.next_tick(),
        })
    }

    pub(crate) fn keep(
        &mut self,
        capture: Capture,
        now_ms: u64,
    ) -> Result<IngestOutcome, EngineError> {
        let fingerprint = Fingerprint::of(self.store.fingerprint_key(), &capture.reps)
            .ok_or(EngineError::Internal)?;
        let at = self.stamp(now_ms);
        let existing = match self.store.find_by_fingerprint(&fingerprint)? {
            Some(id) => self.readable_or_remove(id)?,
            None => None,
        };
        let before = existing.as_ref().map(|old| old.sensitivity);
        let (item, is_new) = match existing {
            Some(old) => (refreshed(old, capture, at), false),
            None => (self.new_item(capture, fingerprint, at, now_ms)?, true),
        };
        let evicted = self.persist(&item)?;
        if evicted.contains(&item.id) {
            // Larger than the image total on its own (a screenshot can be): nothing was kept.
            return Ok(IngestOutcome::Dropped {
                reason: DropReason::TooLarge,
            });
        }
        match before {
            None => self.sync_created(&item, now_ms)?,
            Some(before) => {
                let turned = Self::turned_sensitive(before, item.sensitivity);
                self.sync_used(item.id, at, turned)?;
            }
        }
        Ok(if is_new {
            IngestOutcome::Stored {
                id: item.id,
                evicted,
            }
        } else {
            IngestOutcome::Updated { id: item.id }
        })
    }

    /// The stored item `id`, or `None` after removing a row that can no longer be read (its
    /// content is lost either way; a fresh copy replaces it).
    pub(crate) fn readable_or_remove(&mut self, id: ItemId) -> Result<Option<Item>, EngineError> {
        match self.store.get(id) {
            Ok(item) => Ok(item),
            Err(cy_store::StoreError::Unseal) => {
                self.store.delete(id)?;
                self.forget(&[id]);
                Ok(None)
            }
            Err(error) => Err(error.into()),
        }
    }

    fn new_item(
        &self,
        capture: Capture,
        fingerprint: Fingerprint,
        at: Hlc,
        now_ms: u64,
    ) -> Result<Item, EngineError> {
        Ok(Item {
            id: new_id()?,
            fingerprint,
            reps: capture.reps,
            source: capture.source,
            origin: self.device(),
            first_copied_ms: now_ms,
            last_used: at,
            pinned: false,
            pinned_at: None,
            sensitivity: capture.sensitivity,
            truncated: capture.truncated,
            copy_count: 1,
            pin_key: None,
        })
    }
}

/// The existing item copied again: new last use, missing forms added, and the source app,
/// sensitivity and truncation of the latest copy.
fn refreshed(old: Item, capture: Capture, at: Hlc) -> Item {
    Item {
        source: capture.source,
        sensitivity: capture.sensitivity,
        truncated: capture.truncated,
        ..old.merged_with(capture.reps, at)
    }
}
