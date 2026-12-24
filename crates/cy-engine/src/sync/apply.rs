//! Applying the merge's instructions: every instruction of one operation becomes a store write,
//! and all of them, with the limits, are applied in one transaction.
//!
//! - `Insert`: a new row (never pinned on arrival), marked as coming from its author, with its
//!   tombstone and pin stamps; the id's pending facts are dropped.
//! - `Alias`: an alias record (another device's id for a local item); pending facts dropped.
//! - `SetState`: the item's last use, pin and stamps (a remote pin gets no letter key), or the
//!   tombstone's state.
//! - `Fold`: aliases of `from` point at `into`, `from` becomes an alias, its tombstone goes. A
//!   stored item is never removed by a fold: it is soft-deleted instead (restorable), keeping its
//!   id and aliases.
//! - `SetPending`: a pending-facts record, purged after the tombstone retention, linked to the
//!   peer whose operation stored it. A new one is refused past [`MAX_PENDING_PER_PEER`] for that
//!   peer or [`MAX_PENDING`] in all.
//! - `SetClearWatermark`: the sealed watermark record.
//! - `Hide`: the row is hidden until the given time, remembering which device deleted it.
//! - `Show`: the row is shown again. A tombstone has no content to show and stays gone.
//!
//! Items removed by the limits are remembered as evicted so they are not imported again.

use std::collections::{BTreeSet, HashMap};

use cy_link::DeviceId;
use cy_link::identity::device_tag;
use cy_model::{Item, ItemId, Sensitivity};
use cy_store::{Enforce, Evicted, Space, SyncRow, SyncWrite};
use cy_sync::limits::{MAX_PENDING, MAX_PENDING_PER_PEER, SOFT_DELETE_MS, TOMBSTONE_RETENTION_MS};
use cy_sync::{Instruction, ItemState};

use super::codec::{
    Tombstone, alias_named, alias_record, pending_link, pending_record, tombstone_record,
};
use super::view::{Local, resolve};
use super::{Hidden, WATERMARK_KEY};
use crate::{Engine, EngineError};

/// What applying instructions changed.
#[derive(Debug, Default)]
pub(crate) struct Applied {
    /// Items stored, shown, hidden or changed.
    pub(crate) touched: BTreeSet<ItemId>,
    /// New items.
    pub(crate) inserted: Vec<ItemId>,
    /// Another device's ids that now name local items: `(remote, local)`.
    pub(crate) aliased: Vec<(ItemId, ItemId)>,
    /// Items the limits removed.
    pub(crate) evicted: Vec<Evicted>,
    /// Pending facts not stored because the bound on pending facts was reached.
    pub(crate) refused_pending: u32,
}

/// The writes planned so far, and the items and tombstones as they will be after them.
#[derive(Default)]
struct Plan {
    writes: Vec<SyncWrite>,
    items: HashMap<ItemId, Item>,
    tombs: HashMap<ItemId, Tombstone>,
    removed: BTreeSet<ItemId>,
    applied: Applied,
}

enum Target {
    Item(Item),
    Tomb(Tombstone),
}

impl Engine {
    /// Applies `instructions` (from an operation of `author`, or of this device for `None`) at
    /// `now_ms`, in one transaction, and updates the in-memory history.
    pub(crate) fn apply_instructions(
        &mut self,
        instructions: Vec<Instruction>,
        author: Option<DeviceId>,
        also: Option<SyncWrite>,
        now_ms: u64,
    ) -> Result<Applied, EngineError> {
        let mut plan = Plan::default();
        for instruction in instructions {
            self.plan(&mut plan, instruction, author, now_ms)?;
        }
        // In the same transaction: a pause the operation makes is stored with it, or neither.
        plan.writes.extend(also);
        let limits = self.settings().limits();
        let evicted = self.store.apply_sync(
            plan.writes,
            Some(Enforce {
                limits: &limits,
                remember_until_ms: Some(now_ms.saturating_add(TOMBSTONE_RETENTION_MS)),
            }),
        )?;
        let mut applied = plan.applied;
        let gone: Vec<ItemId> = evicted.iter().map(|e| e.id).collect();
        self.forget(&gone);
        applied.touched.retain(|id| !gone.contains(id));
        self.refresh(&applied.touched)?;
        applied.evicted = evicted;
        Ok(applied)
    }

    fn plan(
        &self,
        plan: &mut Plan,
        instruction: Instruction,
        author: Option<DeviceId>,
        now_ms: u64,
    ) -> Result<(), EngineError> {
        let until = now_ms.saturating_add(TOMBSTONE_RETENTION_MS);
        match instruction {
            Instruction::Insert {
                id,
                author,
                reps,
                fingerprint,
                state,
            } => {
                let item = Item {
                    id,
                    fingerprint,
                    reps,
                    source: None,
                    origin: device_tag(author),
                    first_copied_ms: now_ms,
                    last_used: state.last_used,
                    pinned: false,
                    pinned_at: None,
                    sensitivity: Sensitivity::Normal,
                    truncated: false,
                    copy_count: 1,
                    pin_key: None,
                };
                self.plan_insert(plan, with_state(item, &state), author, &state);
            }
            Instruction::Alias { id, local } => {
                plan.writes
                    .push(SyncWrite::Put(alias_record(&self.store, id, local)));
                self.drop_pending(plan, id);
                plan.applied.aliased.push((id, local));
            }
            Instruction::SetState { local, state } => match self.target(plan, local)? {
                Some(Target::Item(item)) => {
                    let item = with_state(item, &state);
                    plan.writes.push(SyncWrite::Save(Box::new(item.clone())));
                    plan.writes.push(stamps(local, &state));
                    plan.items.insert(local, item);
                    plan.applied.touched.insert(local);
                }
                Some(Target::Tomb(tomb)) => {
                    let tomb = Tombstone { state, ..tomb };
                    plan.writes
                        .push(SyncWrite::Put(tombstone_record(&self.store, &tomb, until)?));
                    plan.tombs.insert(local, tomb);
                }
                None => {}
            },
            Instruction::Fold { from, into } => self.fold(plan, from, into, author, now_ms)?,
            Instruction::SetPending { id, pending } => {
                if self.pending_admitted(id, author)? {
                    plan.writes.push(SyncWrite::Put(pending_record(
                        &self.store,
                        id,
                        pending,
                        author,
                        until,
                    )?));
                } else {
                    plan.applied.refused_pending += 1;
                }
            }
            Instruction::SetClearWatermark(watermark) => plan.writes.push(SyncWrite::Meta {
                key: WATERMARK_KEY.to_owned(),
                value: cy_model::SecretBytes::new(watermark.to_bytes().to_vec()),
            }),
            Instruction::Hide {
                local,
                restorable_until_ms,
            } => {
                if let Some(Target::Item(_)) = self.target(plan, local)? {
                    plan.writes.push(SyncWrite::Hide {
                        id: local,
                        until_ms: restorable_until_ms,
                        by: author.map(|device| device.0),
                    });
                    plan.applied.touched.insert(local);
                }
            }
            Instruction::Show { local } => {
                if let Some(Target::Item(_)) = self.target(plan, local)? {
                    plan.writes.push(SyncWrite::Show(local));
                    plan.applied.touched.insert(local);
                }
            }
        }
        Ok(())
    }

    fn plan_insert(&self, plan: &mut Plan, item: Item, author: DeviceId, state: &ItemState) {
        let id = item.id;
        plan.writes.push(SyncWrite::Save(Box::new(item.clone())));
        plan.writes.push(SyncWrite::Created {
            id,
            never_sync: false,
            author: Some(author.0),
        });
        plan.writes.push(stamps(id, state));
        self.drop_pending(plan, id);
        plan.items.insert(id, item);
        plan.applied.touched.insert(id);
        plan.applied.inserted.push(id);
    }

    fn drop_pending(&self, plan: &mut Plan, id: ItemId) {
        plan.writes.push(SyncWrite::Drop {
            space: Space::Pending,
            key: self.store.blind(id.as_bytes()).to_vec(),
        });
    }

    /// Whether pending facts for `id` from `author`'s operation may be stored: always when they
    /// replace facts already kept for `id` or come from this device; otherwise only while the
    /// author and all peers together stay within the bounds. Any member can name ids that do
    /// not exist, so without the bound a stream of pins or deletes of made-up ids would fill the
    /// database (each is kept for the tombstone retention).
    fn pending_admitted(&self, id: ItemId, author: Option<DeviceId>) -> Result<bool, EngineError> {
        let Some(author) = author else {
            return Ok(true);
        };
        let key = self.store.blind(id.as_bytes());
        if self.store.record(Space::Pending, &key)?.is_some() {
            return Ok(true);
        }
        if self.store.count_records(Space::Pending, None)? >= MAX_PENDING {
            return Ok(false);
        }
        let link = pending_link(&self.store, author);
        Ok(self
            .store
            .count_records(Space::Pending, Some(link.as_slice()))?
            < MAX_PENDING_PER_PEER)
    }

    fn fold(
        &self,
        plan: &mut Plan,
        from: ItemId,
        into: ItemId,
        author: Option<DeviceId>,
        now_ms: u64,
    ) -> Result<(), EngineError> {
        let link = self.store.blind(from.as_bytes());
        let source = self.target(plan, from)?;
        if let Some(Target::Item(_)) = source {
            // A fold never deletes content outright. Two stored items never share a fingerprint
            // and the merge refuses to fold an item into a tombstone, so this is not expected;
            // should it happen, the item is soft-deleted like any received delete: hidden,
            // restorable for the soft-delete time, and still answering for its own id and
            // aliases, so a restore brings everything back.
            plan.writes.push(SyncWrite::Hide {
                id: from,
                until_ms: now_ms.saturating_add(SOFT_DELETE_MS),
                by: author.map(|device| device.0),
            });
            plan.applied.touched.insert(from);
            return Ok(());
        }
        for (key, _) in self.store.records_linked(Space::Alias, &link)? {
            plan.writes
                .push(SyncWrite::Put(alias_named(key, &self.store, into)));
        }
        if let Some(Target::Tomb(_)) = source {
            plan.writes.push(SyncWrite::Drop {
                space: Space::Tombstone,
                key: link.to_vec(),
            });
        }
        plan.writes
            .push(SyncWrite::Put(alias_record(&self.store, from, into)));
        plan.items.remove(&from);
        plan.tombs.remove(&from);
        plan.removed.insert(from);
        Ok(())
    }

    /// The item or tombstone stored under `local` (not an alias), as the plan leaves it.
    fn target(&self, plan: &Plan, local: ItemId) -> Result<Option<Target>, EngineError> {
        if plan.removed.contains(&local) {
            return Ok(None);
        }
        if let Some(item) = plan.items.get(&local) {
            return Ok(Some(Target::Item(item.clone())));
        }
        if let Some(tomb) = plan.tombs.get(&local) {
            return Ok(Some(Target::Tomb(*tomb)));
        }
        match resolve(&self.store, local)? {
            Some(Local::Item(row)) if row.id == local => {
                Ok(self.readable_item(local)?.map(Target::Item))
            }
            Some(Local::Tomb(tomb)) if tomb.id == local => Ok(Some(Target::Tomb(tomb))),
            _ => Ok(None),
        }
    }

    /// The stored item `id` (shown or hidden), or `None` when it cannot be read.
    fn readable_item(&self, id: ItemId) -> Result<Option<Item>, EngineError> {
        match self.store.get(id) {
            Ok(item) => Ok(item),
            Err(cy_store::StoreError::Unseal) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// Brings the in-memory history in line with the store for `ids`: shown items are indexed,
    /// soft-deleted ones remembered as hidden, gone ones forgotten. What a soft-deleted item shows
    /// is read when it is listed (it may have changed here).
    pub(crate) fn refresh(&mut self, ids: &BTreeSet<ItemId>) -> Result<(), EngineError> {
        let mut gone = Vec::new();
        for id in ids {
            match self.store.sync_row(*id)? {
                Some(SyncRow {
                    hidden_until_ms: Some(until_ms),
                    hidden_by,
                    ..
                }) => {
                    let hidden = Hidden {
                        until_ms,
                        by: hidden_by.map(DeviceId),
                        summary: None,
                    };
                    self.hidden.insert(*id, hidden);
                    gone.push(*id);
                }
                Some(_) => {
                    self.hidden.remove(id);
                    match self.readable_item(*id)? {
                        Some(item) => self.remember(&item),
                        None => gone.push(*id),
                    }
                }
                None => {
                    self.hidden.remove(id);
                    gone.push(*id);
                }
            }
        }
        // One pass over the index for all of them: a received clear hides the whole history.
        self.forget(&gone);
        Ok(())
    }
}

/// `item` with the last use and pin of `state`. A pin set by sync gets no letter key: the
/// letters are this device's own shortcuts.
fn with_state(item: Item, state: &ItemState) -> Item {
    let pinned = state.is_pinned();
    let item = Item {
        last_used: state.last_used,
        ..item
    };
    match state.pin {
        Some(pin) if pinned != item.pinned => item.with_pinned(pinned, pin.at),
        _ => item,
    }
}

fn stamps(id: ItemId, state: &ItemState) -> SyncWrite {
    SyncWrite::Stamps {
        id,
        deleted_at: state.deleted_at,
        pin_at: state.pin.map(|pin| pin.at),
    }
}
