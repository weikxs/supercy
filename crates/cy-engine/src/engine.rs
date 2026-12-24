//! The engine: one open history with its search index and in-memory summaries. Taking in
//! snapshots is in `ingest`, reading the history in `query`.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use cy_filter::FilterPolicy;
use cy_model::{DeviceTag, Hlc, HlcClock, Item, ItemId};
use cy_platform::KeyStore;
use cy_search::{IndexDoc, SearchIndex};
use cy_store::{Enforce, Store, SyncWrite};
use cy_sync::limits::{MAX_WATERMARK_AHEAD_MS, TOMBSTONE_RETENTION_MS};

use crate::loaded::Loaded;
use crate::pause::PauseState;
use crate::persist::{load_or_create_device, load_settings, settings_write};
use crate::snippets::SnippetBook;
use crate::sync::{Hidden, SyncState, load_sync};
use crate::{EngineError, ItemSummary, Settings};

/// One open history. Methods that change it take `&mut self`; wrap it in a mutex to share it.
pub struct Engine {
    pub(crate) store: Store,
    pub(crate) index: SearchIndex,
    pub(crate) summaries: HashMap<ItemId, ItemSummary>,
    /// When each unpinned sensitive item in the summaries expires, the soonest first.
    expiring: BTreeSet<(u64, ItemId)>,
    /// Soft-deleted items, when they are purged and who hid them; not in the index or the
    /// summaries.
    pub(crate) hidden: HashMap<ItemId, Hidden>,
    pub(crate) clock: HlcClock,
    settings: Settings,
    pub(crate) policy: FilterPolicy,
    pub(crate) pause: PauseState,
    unreadable: usize,
    pub(crate) snippets: SnippetBook,
    /// The snippets record could not be read: it is left untouched and changes are refused.
    pub(crate) snippets_damaged: bool,
    /// The settings record is damaged: the defaults apply, the record is left untouched and
    /// changes are refused until [`Engine::reset_settings`].
    settings_damaged: bool,
    /// Sync, once it is set up.
    pub(crate) sync: Option<Box<SyncState>>,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine")
            .field("items", &self.summaries.len())
            .finish_non_exhaustive()
    }
}

impl Engine {
    /// Opens the history in `dir`, expires what expired by `now_ms`, and loads the rest.
    ///
    /// # Errors
    ///
    /// Storage errors (missing key, locked, newer format, ...) and random-number failures.
    pub fn open(dir: &Path, keystore: &dyn KeyStore, now_ms: u64) -> Result<Self, EngineError> {
        let mut store = Store::open(dir, keystore)?;
        let device = load_or_create_device(&mut store)?;
        let loaded_settings = load_settings(&store)?;
        store.expire(now_ms)?;
        let loaded = Loaded::from_store(&store)?;
        let snippets = SnippetBook::load(&store)?;
        let sync = load_sync(&store, keystore, now_ms)?.map(Box::new);
        let hidden = Hidden::load(&store)?;
        let clock = HlcClock::resume(loaded.newest.map_or(Hlc::new(0, 0, device), |h| {
            Hlc::new(h.wall_ms(), h.counter(), device)
        }));
        let mut engine = Self {
            index: loaded.index,
            expiring: expiring_of(&loaded.summaries),
            summaries: loaded.summaries,
            store,
            clock,
            policy: loaded_settings.policy,
            settings: loaded_settings.settings,
            pause: PauseState::default(),
            unreadable: loaded.unreadable,
            snippets_damaged: snippets.is_none(),
            settings_damaged: loaded_settings.damaged,
            snippets: snippets.unwrap_or_default(),
            hidden,
            sync,
        };
        engine.purge_sync(now_ms)?;
        engine.drop_unlinked_pushes()?;
        Ok(engine)
    }

    /// This device's tag, stamped on the items it copies.
    #[must_use]
    pub fn device(&self) -> DeviceTag {
        self.clock.last().device()
    }

    /// The current settings.
    #[must_use]
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Number of readable items.
    #[must_use]
    pub fn len(&self) -> usize {
        self.summaries.len()
    }

    /// Whether the history is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.summaries.is_empty()
    }

    /// Rows that could not be read when the history was opened (kept on disk untouched).
    #[must_use]
    pub fn unreadable(&self) -> usize {
        self.unreadable
    }

    /// Pins or unpins `id`.
    ///
    /// # Errors
    ///
    /// [`EngineError::NotFound`] for an unknown id; storage failures.
    pub fn set_pinned(&mut self, id: ItemId, pinned: bool, now_ms: u64) -> Result<(), EngineError> {
        // The pin register is last-writer-wins: this pin must be stamped after the item's
        // current one, even when another device stamped that one ahead of this clock.
        let floor = if self.sync.is_some() {
            self.store.sync_row(id)?.and_then(|row| row.pin_at)
        } else {
            None
        };
        let at = self.stamp_after(now_ms, floor);
        let free_key = self.free_pin_key();
        self.update(id, |item| {
            let changed = item.with_pinned(pinned, at);
            match (pinned, changed.pin_key) {
                (true, None) => changed.with_pin_key(free_key),
                _ => changed,
            }
        })?;
        self.sync_pinned(id, pinned, at)
    }

    /// Records that `id` was pasted, moving it to the top.
    ///
    /// # Errors
    ///
    /// [`EngineError::NotFound`] for an unknown id; storage failures.
    pub fn mark_used(&mut self, id: ItemId, now_ms: u64) -> Result<(), EngineError> {
        let floor = self.use_floor(id)?;
        let at = self.stamp_after(now_ms, floor);
        self.update(id, |item| item.touched(at))?;
        self.sync_used(id, at, false)
    }

    /// What a new use of `id` must be stamped after, with sync set up: its last use and its
    /// newest tombstone. Either may come from a device whose clock runs ahead (item operations
    /// may be minutes ahead); a use stamped before them would lower the last use stored here
    /// below the one the other devices hold, and a later delete stamped after the lower one
    /// would hide the item here only.
    pub(crate) fn use_floor(&self, id: ItemId) -> Result<Option<Hlc>, EngineError> {
        if self.sync.is_none() {
            return Ok(None);
        }
        Ok(self.store.sync_row(id)?.map(|row| {
            row.deleted_at
                .map_or(row.last_used, |at| at.max(row.last_used))
        }))
    }

    pub(crate) fn update(
        &mut self,
        id: ItemId,
        change: impl FnOnce(Item) -> Item,
    ) -> Result<(), EngineError> {
        let item = change(self.store.get(id)?.ok_or(EngineError::NotFound)?);
        self.persist(&item)?;
        Ok(())
    }

    /// Deletes `id` at `now_ms`; returns whether it existed. With sync set up the delete reaches
    /// the other devices, and the item is soft-deleted here as there (restorable for 7 days).
    ///
    /// # Errors
    ///
    /// Storage failures.
    pub fn delete(&mut self, id: ItemId, now_ms: u64) -> Result<bool, EngineError> {
        if self.sync.is_some()
            && let Some(row) = self.store.sync_row(id)?
        {
            // A tombstone only hides uses before it, so the delete is stamped after the item's
            // last use (see `stamp_after`).
            let at = self.stamp_after(now_ms, Some(row.last_used));
            self.sync_delete(&row, at)?;
            return Ok(true);
        }
        let existed = self.store.delete(id)?;
        self.hidden.remove(&id);
        self.forget(&[id]);
        Ok(existed)
    }

    /// Deletes everything, or everything but the pinned items, at `now_ms`; returns how many were
    /// deleted.
    /// With sync set up the clear reaches the other devices (when clears are synced), and the
    /// items are soft-deleted here as there (restorable for 7 days).
    ///
    /// # Errors
    ///
    /// Storage failures.
    pub fn clear(&mut self, keep_pinned: bool, now_ms: u64) -> Result<usize, EngineError> {
        if self.sync.is_some() {
            let mut rows = self.store.sync_rows()?;
            rows.retain(|row| row.hidden_until_ms.is_none() && (!keep_pinned || !row.pinned));
            // The watermark clears uses at or before it: at least every cleared item's last use.
            let newest = rows.iter().map(|row| row.last_used).max();
            let at = self.stamp_after(now_ms, newest);
            self.sync_clear(&rows, at)?;
            return Ok(rows.len());
        }
        let deleted = self.store.clear(keep_pinned)?;
        let loaded = Loaded::from_store(&self.store)?;
        self.index = loaded.index;
        self.expiring = expiring_of(&loaded.summaries);
        self.summaries = loaded.summaries;
        self.hidden = Hidden::load(&self.store)?;
        Ok(deleted)
    }

    /// Deletes sensitive items that expired by `now_ms`; returns when to call again, if ever.
    ///
    /// # Errors
    ///
    /// Storage failures.
    pub fn tick(&mut self, now_ms: u64) -> Result<Option<u64>, EngineError> {
        // The summaries know every expiry, so the database is touched only when something is due.
        if self.next_expiry().is_some_and(|at| at <= now_ms) {
            let expired = self.store.expire(now_ms)?;
            self.forget(&expired);
            for id in &expired {
                self.hidden.remove(id);
            }
        }
        if self.next_purge().is_some_and(|at| at <= now_ms) {
            self.purge_sync(now_ms)?;
        }
        self.pause = self.pause.settled(now_ms);
        Ok(self.next_tick())
    }

    /// The next time something is due: a sensitive item expires, a timed pause ends or a
    /// soft-deleted item is purged.
    pub(crate) fn next_tick(&self) -> Option<u64> {
        [self.next_expiry(), self.pause.wake_at(), self.next_purge()]
            .into_iter()
            .flatten()
            .min()
    }

    /// The earliest expiry of an unpinned sensitive item, kept with the in-memory summaries.
    fn next_expiry(&self) -> Option<u64> {
        self.expiring.first().map(|(at, _)| *at)
    }

    /// Validates, stores and applies `settings`; lowered limits take effect at once.
    ///
    /// # Errors
    ///
    /// [`EngineError::Setting`] for a value out of range (nothing changes); storage failures,
    /// among them `Corrupt` when the stored settings record is damaged (it is kept as it is;
    /// see [`Engine::reset_settings`]).
    pub fn update_settings(&mut self, settings: Settings) -> Result<&Settings, EngineError> {
        let policy = settings.validated_policy()?;
        if self.settings_damaged {
            return Err(EngineError::Store(cy_store::StoreError::Corrupt));
        }
        self.apply_settings(settings, policy)?;
        Ok(&self.settings)
    }

    /// Whether the stored settings record is damaged: it was left as it is, the defaults
    /// apply, and changes are refused until [`Engine::reset_settings`].
    #[must_use]
    pub fn settings_damaged(&self) -> bool {
        self.settings_damaged
    }

    /// Replaces a damaged settings record with the defaults, on the user's request; changes
    /// are accepted again. Does nothing when the record is not damaged.
    ///
    /// # Errors
    ///
    /// Storage failures; the record stays damaged then.
    pub fn reset_settings(&mut self) -> Result<&Settings, EngineError> {
        if self.settings_damaged {
            let defaults = Settings::default();
            let policy = defaults.validated_policy()?;
            self.apply_settings(defaults, policy)?;
            self.settings_damaged = false;
        }
        Ok(&self.settings)
    }

    /// Stores `settings` in the transaction that applies their limits, so a failure changes
    /// neither, then takes them into effect.
    fn apply_settings(
        &mut self,
        settings: Settings,
        policy: FilterPolicy,
    ) -> Result<(), EngineError> {
        let stored = settings_write(&settings)?;
        let removed = self.enforce(vec![stored], &settings)?;
        self.forget(&removed);
        if self.settings.restore_pins && !settings.restore_pins {
            self.forget_saved_pins()?;
        }
        self.policy = policy;
        self.settings = settings;
        Ok(())
    }

    /// Approximate heap memory held by the engine's in-memory state (index and summaries).
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        let per_entry = std::mem::size_of::<(ItemId, ItemSummary)>() + std::mem::size_of::<u64>();
        self.index.heap_bytes()
            + self.summaries.capacity() * per_entry
            + self
                .summaries
                .values()
                .map(ItemSummary::heap_bytes)
                .sum::<usize>()
    }

    pub(crate) fn stamp(&mut self, now_ms: u64) -> Hlc {
        let (clock, stamp) = self.clock.tick(now_ms);
        self.clock = clock;
        stamp
    }

    /// The next stamp at `now_ms` that is also later than `floor`, for a local change that must
    /// order after a stamp already stored here: a delete after the item's last use, a clear
    /// after the last use of everything it clears, a pin after the item's pin register.
    ///
    /// The clock follows received stamps only up to `MAX_WATERMARK_AHEAD_MS` ahead of the wall
    /// clock (`receive_op`), so deletes and clears are normally stamped no further ahead than
    /// other devices accept them right away. When an item's own stamp is further ahead (its
    /// last use came from a device whose clock runs ahead, or that stamped it ahead on purpose)
    /// the delete must still follow it, or it would hide nothing anywhere; so the stamp follows
    /// `floor`. Such a delete is ahead of the other devices' clocks; they hold it back until
    /// they caught up (`Rejection::WatermarkAhead` is deferred, not refused), so it is late but
    /// never lost, and it never ends a session.
    ///
    /// The clock itself follows `floor` only as far as on receive: were it to move all the way,
    /// every later change would be stamped that far ahead too, and a later clear would set a
    /// watermark minutes ahead that hides what the other devices copy meanwhile. Later changes
    /// of the same item order after this one through their own floor (its last use, its
    /// tombstone, its pin register).
    pub(crate) fn stamp_after(&mut self, now_ms: u64, floor: Option<Hlc>) -> Hlc {
        let Some(floor) = floor else {
            return self.stamp(now_ms);
        };
        let (clock, stamp) = self
            .clock
            .observe_bounded(floor, now_ms, MAX_WATERMARK_AHEAD_MS);
        self.clock = clock;
        if is_after(stamp, floor) {
            return stamp;
        }
        let own = Hlc::new(floor.wall_ms(), floor.counter(), stamp.device());
        HlcClock::resume(own).tick(now_ms).1
    }

    /// Saves `item`, applies the limits and updates the in-memory state; returns the items the
    /// limits removed (which may include `item` itself).
    pub(crate) fn persist(&mut self, item: &Item) -> Result<Vec<ItemId>, EngineError> {
        let limits = self.settings.limits();
        let remember_until_ms = self.remember_evicted_until();
        let evicted: Vec<ItemId> = self
            .store
            .save_enforcing(
                item,
                Enforce {
                    limits: &limits,
                    remember_until_ms,
                },
            )?
            .into_iter()
            .map(|e| e.id)
            .collect();
        self.remember(item);
        self.forget(&evicted);
        Ok(evicted)
    }

    /// Applies `writes` and the limits of `settings` in one transaction; returns the evicted
    /// items. With sync set up they are remembered as evicted, so sync does not bring them back.
    fn enforce(
        &mut self,
        writes: Vec<SyncWrite>,
        settings: &Settings,
    ) -> Result<Vec<ItemId>, EngineError> {
        let limits = settings.limits();
        let remember_until_ms = self.remember_evicted_until();
        let evicted = self.store.apply_sync(
            writes,
            Some(Enforce {
                limits: &limits,
                remember_until_ms,
            }),
        )?;
        Ok(evicted.into_iter().map(|e| e.id).collect())
    }

    /// Until when evicted items are remembered: with sync set up, as long as tombstones are kept.
    fn remember_evicted_until(&self) -> Option<u64> {
        self.sync.is_some().then(|| {
            self.clock
                .last()
                .wall_ms()
                .saturating_add(TOMBSTONE_RETENTION_MS)
        })
    }

    pub(crate) fn remember(&mut self, item: &Item) {
        self.index.upsert(&IndexDoc::from_item(item));
        let summary = ItemSummary::of(item);
        let at = expiry_of(&summary);
        if let Some(old) = self.summaries.insert(item.id, summary) {
            self.unexpire(&old);
        }
        if let Some(at) = at {
            self.expiring.insert((at, item.id));
        }
    }

    /// Takes `ids` out of the index and the summaries, in one pass over the index.
    pub(crate) fn forget(&mut self, ids: &[ItemId]) {
        self.index.remove_many(ids);
        for id in ids {
            if let Some(old) = self.summaries.remove(id) {
                self.unexpire(&old);
            }
        }
    }

    /// Drops the expiry of `old`, a summary that was replaced or removed.
    fn unexpire(&mut self, old: &ItemSummary) {
        if let Some(at) = expiry_of(old) {
            self.expiring.remove(&(at, old.id));
        }
    }
}

/// When `summary`'s item expires, if it is unpinned and sensitive.
fn expiry_of(summary: &ItemSummary) -> Option<u64> {
    summary.sensitive_until_ms.filter(|_| !summary.pinned)
}

/// The expiries of the unpinned sensitive items among `summaries`.
fn expiring_of(summaries: &HashMap<ItemId, ItemSummary>) -> BTreeSet<(u64, ItemId)> {
    summaries
        .values()
        .filter_map(|summary| expiry_of(summary).map(|at| (at, summary.id)))
        .collect()
}

/// Whether `stamp` orders after `floor` whatever devices made them.
fn is_after(stamp: Hlc, floor: Hlc) -> bool {
    (stamp.wall_ms(), stamp.counter()) > (floor.wall_ms(), floor.counter())
}
