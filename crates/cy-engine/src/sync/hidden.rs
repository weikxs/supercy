//! Soft-deleted items (H4): deletes and clears received from other devices hide items, which can
//! be restored for [`SOFT_DELETE_MS`](cy_sync::limits::SOFT_DELETE_MS); after that their content
//! goes and a tombstone stays as long as tombstones are kept.

use std::collections::{BTreeSet, HashMap};

use cy_link::DeviceId;
use cy_model::ItemId;
use cy_store::{Store, SyncWrite};
use cy_sync::limits::TOMBSTONE_RETENTION_MS;

use super::codec::{Tombstone, tombstone_record};
use super::view::row_state;
use crate::{Engine, EngineError, ItemSummary};

/// A soft-deleted item, for the devices page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HiddenItem {
    /// What the item shows.
    pub summary: ItemSummary,
    /// Restorable until then (milliseconds since the Unix epoch).
    pub restorable_until_ms: u64,
    /// The device whose delete or clear hid it; `None` for this device.
    pub deleted_by: Option<DeviceId>,
}

/// Most soft-deleted items [`Engine::recently_hidden`] lists.
pub const RECENTLY_HIDDEN_LIMIT: usize = 100;

/// A soft-deleted item as the engine keeps it in memory.
#[derive(Clone, Debug)]
pub(crate) struct Hidden {
    /// Restorable until then (milliseconds since the Unix epoch).
    pub(crate) until_ms: u64,
    /// The device whose delete or clear hid it; `None` for this device.
    pub(crate) by: Option<DeviceId>,
    /// What it shows, once known: kept from the list when this device hides a shown item,
    /// otherwise read the first time it is listed.
    pub(crate) summary: Option<ItemSummary>,
}

impl Hidden {
    /// The soft-deleted items in `store`; their summaries are read when they are listed.
    pub(crate) fn load(store: &Store) -> Result<HashMap<ItemId, Self>, EngineError> {
        Ok(store
            .hidden_rows()?
            .into_iter()
            .map(|row| {
                let hidden = Self {
                    until_ms: row.until_ms,
                    by: row.by.map(DeviceId),
                    summary: None,
                };
                (row.id, hidden)
            })
            .collect())
    }
}

impl Engine {
    /// The most recently soft-deleted items (at most [`RECENTLY_HIDDEN_LIMIT`]), the soonest
    /// purged first. Rows that cannot be read are left out. What each item shows is read once and
    /// kept, so listing again reads no content.
    ///
    /// # Errors
    ///
    /// Storage failures.
    pub fn recently_hidden(&mut self) -> Result<Vec<HiddenItem>, EngineError> {
        let mut out = Vec::new();
        for id in self.store.hidden_ids()?.into_iter().rev() {
            if out.len() == RECENTLY_HIDDEN_LIMIT {
                break;
            }
            if let Some(item) = self.hidden_item(id) {
                out.push(item);
            }
        }
        out.reverse();
        Ok(out)
    }

    /// How many items are soft-deleted (listed or not).
    #[must_use]
    pub fn hidden_count(&self) -> usize {
        self.hidden.len()
    }

    /// Soft-deleted item `id` as listed, reading what it shows the first time; `None` when it is
    /// not soft-deleted or cannot be read.
    fn hidden_item(&mut self, id: ItemId) -> Option<HiddenItem> {
        if self.hidden.get(&id)?.summary.is_none() {
            let Ok(Some(item)) = self.store.get(id) else {
                return None;
            };
            self.hidden.get_mut(&id)?.summary = Some(ItemSummary::of(&item));
        }
        let hidden = self.hidden.get(&id)?;
        let summary = hidden.summary.clone()?;
        Some(HiddenItem {
            summary,
            restorable_until_ms: hidden.until_ms,
            deleted_by: hidden.by,
        })
    }

    /// This device soft-deleted the items `ids` until `until_ms` (only hiding them, nothing else
    /// changed): they leave the list and are kept as hidden with what they showed (a hidden item
    /// has no letter key), without reading anything back.
    pub(crate) fn hidden_here(&mut self, ids: &[ItemId], until_ms: u64) {
        for id in ids {
            let summary = match self.summaries.get(id) {
                Some(shown) => Some(ItemSummary {
                    pin_key: None,
                    ..shown.clone()
                }),
                None => self
                    .hidden
                    .get(id)
                    .and_then(|hidden| hidden.summary.clone()),
            };
            let hidden = Hidden {
                until_ms,
                by: None,
                summary,
            };
            self.hidden.insert(*id, hidden);
        }
        self.forget(ids);
    }

    /// Restores soft-deleted item `id` at `now_ms`: it is shown again as just used, and other
    /// devices hear about that use (unless it is never synced).
    ///
    /// # Errors
    ///
    /// [`EngineError::NotFound`] when `id` is not a soft-deleted item; storage failures.
    pub fn restore_hidden(&mut self, id: ItemId, now_ms: u64) -> Result<(), EngineError> {
        if !self.hidden.contains_key(&id) {
            return Err(EngineError::NotFound);
        }
        let item = self.store.get(id)?.ok_or(EngineError::NotFound)?;
        // The use that restores it must come after its tombstone, or it stays deleted elsewhere.
        let deleted_at = self.store.sync_row(id)?.and_then(|row| row.deleted_at);
        let at = self.stamp_after(now_ms, deleted_at);
        self.store.apply_sync(
            vec![
                SyncWrite::Save(Box::new(item.touched(at))),
                SyncWrite::Show(id),
            ],
            None,
        )?;
        self.sync_used(id, at, false)?;
        self.refresh(&BTreeSet::from([id]))
    }

    /// The earliest time a soft-deleted item is purged.
    pub(crate) fn next_purge(&self) -> Option<u64> {
        self.hidden.values().map(|hidden| hidden.until_ms).min()
    }

    /// Purges soft-deleted items whose time ran out at `now_ms` (their content goes, a tombstone
    /// stays), and sync records whose time ran out.
    pub(crate) fn purge_sync(&mut self, now_ms: u64) -> Result<(), EngineError> {
        let due: Vec<ItemId> = self
            .hidden
            .iter()
            .filter(|(_, hidden)| hidden.until_ms <= now_ms)
            .map(|(id, _)| *id)
            .collect();
        let mut writes = Vec::new();
        for id in &due {
            let Some(row) = self.store.sync_row(*id)? else {
                continue;
            };
            writes.push(SyncWrite::Remove(*id));
            if self.sync.is_some() {
                let tombstone = Tombstone {
                    id: *id,
                    fingerprint: row.fingerprint,
                    state: row_state(&row),
                };
                let until = now_ms.saturating_add(TOMBSTONE_RETENTION_MS);
                writes.push(SyncWrite::Put(tombstone_record(
                    &self.store,
                    &tombstone,
                    until,
                )?));
            }
        }
        if !writes.is_empty() {
            self.store.apply_sync(writes, None)?;
        }
        for id in due {
            self.hidden.remove(&id);
        }
        self.store.purge_records(now_ms)?;
        Ok(())
    }
}
