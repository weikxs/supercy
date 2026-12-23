//! What this device signs when its own history changes (M2, M4, T17, T18).
//!
//! Each local change is passed through `cy_sync::outbound`, which leaves out what is never
//! synced; the operation that comes back is signed, numbered and appended to this device's log
//! in the same transaction as the change's sync bookkeeping. Nothing is logged until sync is set
//! up. An item is never synced when it is created sensitive, while recording is paused, or while
//! sync is not running (not set up, switched off or paused): decided once, when it is created.

use std::collections::BTreeSet;

use cy_model::{Hlc, Item, ItemId, Sensitivity};
use cy_store::{Space, SyncRow, SyncWrite};
use cy_sync::limits::{CATCH_UP_HORIZON_MS, SOFT_DELETE_MS, TOMBSTONE_RETENTION_MS};
use cy_sync::{ItemFacts, LocalChange, OpBody, never_sync_at_creation, outbound};

use super::codec::{op_link, op_record, read_op, u64_value};
use super::{LOG_LINKED_KEY, OP_SEQ_KEY};
use crate::{Engine, EngineError};

/// How long an operation stays in the log: uses and pushes as long as catch-up reaches back for
/// them, the rest as long as tombstones are kept.
fn log_until(body: &OpBody) -> u64 {
    let keep = match body {
        OpBody::Push { .. } | OpBody::Touch { .. } => CATCH_UP_HORIZON_MS,
        _ => TOMBSTONE_RETENTION_MS,
    };
    body.stamp().wall_ms().saturating_add(keep)
}

/// Until when an item soft-deleted here at `at` can be restored.
fn restorable_until(at: Hlc) -> u64 {
    at.wall_ms().saturating_add(SOFT_DELETE_MS)
}

/// The writes that soft-delete `row`'s item at `at`, as a delete (a newer tombstone) or under a
/// clear's watermark.
fn soft_delete(row: &SyncRow, at: Hlc, as_delete: bool) -> Vec<SyncWrite> {
    let mut writes = vec![SyncWrite::Hide {
        id: row.id,
        until_ms: restorable_until(at),
        by: None,
    }];
    if as_delete {
        writes.push(SyncWrite::Stamps {
            id: row.id,
            deleted_at: row.deleted_at.max(Some(at)),
            pin_at: row.pin_at,
        });
    }
    writes
}

fn facts(row: &SyncRow) -> ItemFacts {
    ItemFacts {
        own: row.author.is_none(),
        never_sync: row.never_sync,
    }
}

impl Engine {
    /// Whether sync is set up, switched on and not paused.
    pub(crate) fn sync_running(&self) -> bool {
        self.sync.is_some() && self.settings().sync_enabled && !self.settings().sync_paused
    }

    /// Applies `writes` and logs `bodies` as this device's next operations, in one transaction.
    /// Without sync set up only `writes` are applied.
    pub(crate) fn log_with(
        &mut self,
        mut writes: Vec<SyncWrite>,
        bodies: Vec<OpBody>,
    ) -> Result<(), EngineError> {
        let mut author = None;
        if let Some(sync) = self.sync.as_deref() {
            let mut next = sync.author;
            for body in bodies {
                let until = log_until(&body);
                let (after, op) = next.issue(&sync.identity, sync.group.group_id(), body);
                writes.push(SyncWrite::Put(op_record(&self.store, &op, until)));
                next = after;
            }
            if next != sync.author {
                writes.push(SyncWrite::Meta {
                    key: OP_SEQ_KEY.to_owned(),
                    value: u64_value(next.last_seq()),
                });
                author = Some(next);
            }
        }
        if writes.is_empty() {
            return Ok(());
        }
        self.store.apply_sync(writes, None)?;
        if let (Some(author), Some(sync)) = (author, self.sync.as_deref_mut()) {
            sync.author = author;
        }
        Ok(())
    }

    /// A new item was copied here (or captured, or imported) at `now_ms`.
    pub(crate) fn sync_created(&mut self, item: &Item, now_ms: u64) -> Result<(), EngineError> {
        if self.sync.is_none() {
            return Ok(());
        }
        let never_sync = never_sync_at_creation(item.sensitivity, self.pause.is_paused(now_ms))
            || !self.sync_running();
        if never_sync {
            // Rows are created never-sync; nothing to change or send.
            return Ok(());
        }
        let facts = ItemFacts {
            own: true,
            never_sync,
        };
        let body = outbound(LocalChange::Created(item), facts);
        self.log_with(
            vec![SyncWrite::Created {
                id: item.id,
                never_sync,
                author: None,
            }],
            body.into_iter().collect(),
        )
    }

    /// Item `id` was copied again or pasted at `at`; `turned_sensitive` when this copy found it
    /// sensitive and the earlier ones did not. A soft-deleted item used again is shown again.
    pub(crate) fn sync_used(
        &mut self,
        id: ItemId,
        at: Hlc,
        turned_sensitive: bool,
    ) -> Result<(), EngineError> {
        let Some(row) = self.store.sync_row(id)? else {
            return Ok(());
        };
        let mut writes = Vec::new();
        let shown = row.hidden_until_ms.is_some();
        if shown {
            writes.push(SyncWrite::Show(id));
        }
        let body = if turned_sensitive && !row.never_sync {
            writes.push(SyncWrite::NeverSync(id));
            writes.extend(self.forget_logged(id)?);
            outbound(LocalChange::BecameSensitive { id, at }, facts(&row))
        } else {
            outbound(LocalChange::Used { id, at }, facts(&row))
        };
        self.log_with(writes, self.sync_bodies(body))?;
        if shown {
            self.refresh(&BTreeSet::from([id]))?;
        }
        Ok(())
    }

    /// Item `id` was pinned or unpinned at `at`. The pin register is kept even without sync.
    pub(crate) fn sync_pinned(
        &mut self,
        id: ItemId,
        pinned: bool,
        at: Hlc,
    ) -> Result<(), EngineError> {
        let Some(row) = self.store.sync_row(id)? else {
            return Ok(());
        };
        let body = outbound(LocalChange::PinChanged { id, pinned, at }, facts(&row));
        self.log_with(
            vec![SyncWrite::Stamps {
                id,
                deleted_at: row.deleted_at,
                pin_at: Some(at),
            }],
            self.sync_bodies(body),
        )
    }

    /// Deletes `row`'s item at `at` with sync set up. Like a delete received from another
    /// device it is a soft delete: hidden at once, restorable for [`SOFT_DELETE_MS`], then its
    /// content goes and a tombstone stays. Keeping the content that long lets a newer use of the
    /// item on another device bring it back here too, as it does everywhere else.
    pub(crate) fn sync_delete(&mut self, row: &SyncRow, at: Hlc) -> Result<(), EngineError> {
        let body = outbound(LocalChange::Deleted { id: row.id, at }, facts(row));
        self.log_with(soft_delete(row, at, true), body.into_iter().collect())?;
        self.hidden_here(&[row.id], restorable_until(at));
        Ok(())
    }

    /// Clears the history at `at` with sync set up: every row in `rows` (the shown unpinned
    /// items, and the pinned ones unless they are kept) is soft-deleted, pinned ones as deleted.
    /// The clear is logged when clears are synced, and each pinned item removed as a delete.
    pub(crate) fn sync_clear(&mut self, rows: &[SyncRow], at: Hlc) -> Result<(), EngineError> {
        let mut writes = vec![SyncWrite::Meta {
            key: super::WATERMARK_KEY.to_owned(),
            value: cy_model::SecretBytes::new(at.to_bytes().to_vec()),
        }];
        let mut bodies = Vec::new();
        if self.settings().sync_clear {
            bodies.extend(outbound(
                LocalChange::Cleared { watermark: at },
                ItemFacts::default(),
            ));
        }
        for row in rows {
            if row.pinned {
                bodies.extend(outbound(
                    LocalChange::Deleted { id: row.id, at },
                    facts(row),
                ));
            }
            writes.extend(soft_delete(row, at, row.pinned));
        }
        self.log_with(writes, bodies)?;
        // Every row was only hidden: the in-memory history follows without reading any back.
        let ids: Vec<ItemId> = rows.iter().map(|row| row.id).collect();
        self.hidden_here(&ids, restorable_until(at));
        Ok(())
    }

    /// A received item `remote` turned out to be local item `local` (same content) at `at`.
    pub(crate) fn sync_folded(
        &mut self,
        remote: ItemId,
        local: ItemId,
        at: Hlc,
    ) -> Result<(), EngineError> {
        let Some(row) = self.store.sync_row(local)? else {
            return Ok(());
        };
        let body = outbound(LocalChange::Folded { remote, local, at }, facts(&row));
        self.log_with(Vec::new(), self.sync_bodies(body))
    }

    /// Drops this device's logged operations about `id` except its deletes, for an item that
    /// turned sensitive. While the item is stored its never-sync mark keeps them from being
    /// sent, but the mark goes with the row (when the sensitive item expires, is evicted or is
    /// purged), and its push, with the content, stays in the log for a day: a catch-up request
    /// from the start of the log would send it again. Dropped from the log, it cannot be. The
    /// delete stays: that is how the item leaves the other devices.
    /// Drops, once, the pushes in this device's log that are not linked to their item: logged by
    /// a version that did not link them, they would stay in the log (and go out in catch-up)
    /// after their item turned sensitive, when the linked records about it are forgotten.
    ///
    /// # Errors
    ///
    /// Storage failures.
    pub(crate) fn drop_unlinked_pushes(&mut self) -> Result<(), EngineError> {
        if self.sync.is_none() || self.store.read_meta(LOG_LINKED_KEY)?.is_some() {
            return Ok(());
        }
        let mut writes = Vec::new();
        for (key, value) in self.store.records_after(Space::OwnOp, &[])? {
            let Ok(op) = read_op(&value) else {
                continue;
            };
            let OpBody::Push { id, .. } = op.body else {
                continue;
            };
            let linked = self
                .store
                .records_linked(Space::OwnOp, &op_link(&self.store, id))?;
            if !linked.iter().any(|(linked_key, _)| *linked_key == key) {
                writes.push(SyncWrite::Drop {
                    space: Space::OwnOp,
                    key,
                });
            }
        }
        writes.push(SyncWrite::Meta {
            key: LOG_LINKED_KEY.to_owned(),
            value: u64_value(1),
        });
        self.store.apply_sync(writes, None)?;
        Ok(())
    }

    fn forget_logged(&self, id: ItemId) -> Result<Vec<SyncWrite>, EngineError> {
        let mut writes = Vec::new();
        for (key, value) in self
            .store
            .records_linked(Space::OwnOp, &op_link(&self.store, id))?
        {
            if !matches!(read_op(&value)?.body, OpBody::Delete { .. }) {
                writes.push(SyncWrite::Drop {
                    space: Space::OwnOp,
                    key,
                });
            }
        }
        Ok(writes)
    }

    /// `body` as the operations to log: none without sync.
    fn sync_bodies(&self, body: Option<OpBody>) -> Vec<OpBody> {
        if self.sync.is_some() {
            body.into_iter().collect()
        } else {
            Vec::new()
        }
    }

    /// Whether `sensitivity` makes a copy of an item sensitive when it was not.
    pub(crate) const fn turned_sensitive(before: Sensitivity, after: Sensitivity) -> bool {
        matches!(
            (before, after),
            (Sensitivity::Normal, Sensitivity::Sensitive { .. })
        )
    }
}
