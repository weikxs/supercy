//! Taking in a clipboard snapshot: the pause gate, the filter, and storing what is kept.

use cy_filter::{Capture, DropReason, FilterDecision, data_markers, decide};
use cy_model::{ClipboardSnapshot, Fingerprint, Hlc, Item, ItemId, SourceApp};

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

/// What [`Engine::ingest`] will do with a clipboard change, from its type names alone, so a
/// shell reads only what is used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapturePlan {
    /// The outcome ingest gives whatever the data: paused, skipped, or dropped before the
    /// content is read (a marker read from its data can only turn the reason into
    /// [`DropReason::Concealed`]). The shell then hands over the type names and `wanted` only.
    pub drop_without_data: Option<IngestOutcome>,
    /// For each type of each item, whether ingest uses its data.
    pub wanted: Vec<Vec<bool>>,
}

impl Engine {
    /// Plans the reading of a change with these type names (one list per item), copied from
    /// `front_app` at `now_ms`, under the current settings and pause state. Changes nothing:
    /// a copy to skip is still counted by the ingest that follows.
    #[must_use]
    pub fn capture_plan(
        &self,
        items: &[Vec<String>],
        front_app: Option<&SourceApp>,
        now_ms: u64,
    ) -> CapturePlan {
        let gated = match self.pause.gate(now_ms).1 {
            Gate::Paused => Some(IngestOutcome::Paused),
            Gate::Skipped => Some(IngestOutcome::Skipped),
            Gate::Record => None,
        };
        if let Some(outcome) = gated {
            return CapturePlan {
                drop_without_data: Some(outcome),
                wanted: data_markers(items),
            };
        }
        let plan = cy_filter::capture_plan(items, front_app, &self.policy);
        CapturePlan {
            drop_without_data: plan
                .drop_without_data
                .map(|reason| IngestOutcome::Dropped { reason }),
            wanted: plan.wanted,
        }
    }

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
        let existing = match self.store.find_by_fingerprint(&fingerprint)? {
            Some(id) => self.readable_or_remove(id)?,
            None => None,
        };
        // Copied again: the new use follows the one stored, which may be stamped ahead.
        let floor = match &existing {
            Some(old) => self.use_floor(old.id)?,
            None => None,
        };
        let at = self.stamp_after(now_ms, floor);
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
