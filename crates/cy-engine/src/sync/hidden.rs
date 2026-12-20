//! Soft-deleted items (H4): deletes and clears received from other devices hide items, which can
//! be restored for [`SOFT_DELETE_MS`](cy_sync::limits::SOFT_DELETE_MS); after that their content
//! goes and a tombstone stays as long as tombstones are kept.

use std::collections::BTreeSet;

use cy_link::DeviceId;
use cy_model::ItemId;
use cy_store::SyncWrite;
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

impl Engine {
    /// The soft-deleted items, the soonest purged first. Rows that cannot be read are left out.
    ///
    /// # Errors
    ///
    /// Storage failures.
    pub fn recently_hidden(&self) -> Result<Vec<HiddenItem>, EngineError> {
        let mut out = Vec::new();
        for row in self.store.hidden_rows()? {
            let Ok(Some(item)) = self.store.get(row.id) else {
                continue;
            };
            out.push(HiddenItem {
                summary: ItemSummary::of(&item),
                restorable_until_ms: row.until_ms,
                deleted_by: row.by.map(DeviceId),
            });
        }
        Ok(out)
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
        let at = self.stamp(now_ms);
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
        self.hidden.values().min().copied()
    }

    /// Purges soft-deleted items whose time ran out at `now_ms` (their content goes, a tombstone
    /// stays), and sync records whose time ran out.
    pub(crate) fn purge_sync(&mut self, now_ms: u64) -> Result<(), EngineError> {
        let due: Vec<ItemId> = self
            .hidden
            .iter()
            .filter(|(_, until)| **until <= now_ms)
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
