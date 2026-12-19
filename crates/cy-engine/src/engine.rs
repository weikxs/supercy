//! The engine: one open history with its search index and in-memory summaries. Taking in
//! snapshots is in `ingest`, reading the history in `query`.

use std::collections::HashMap;
use std::path::Path;

use cy_filter::FilterPolicy;
use cy_model::{DeviceTag, Hlc, HlcClock, Item, ItemId};
use cy_platform::KeyStore;
use cy_search::{IndexDoc, SearchIndex};
use cy_store::Store;

use crate::pause::PauseState;
use crate::persist::{load_or_create_device, load_settings, save_settings};
use crate::snippets::SnippetBook;
use crate::{EngineError, ItemSummary, Settings};

/// One open history. Methods that change it take `&mut self`; wrap it in a mutex to share it.
pub struct Engine {
    pub(crate) store: Store,
    pub(crate) index: SearchIndex,
    pub(crate) summaries: HashMap<ItemId, ItemSummary>,
    clock: HlcClock,
    settings: Settings,
    pub(crate) policy: FilterPolicy,
    pub(crate) pause: PauseState,
    unreadable: usize,
    pub(crate) snippets: SnippetBook,
    /// The snippets record could not be read: it is left untouched and changes are refused.
    pub(crate) snippets_damaged: bool,
    /// The settings record could not be read: the defaults apply, the record is left untouched
    /// and changes are refused.
    settings_damaged: bool,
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
        let clock = HlcClock::resume(loaded.newest.map_or(Hlc::new(0, 0, device), |h| {
            Hlc::new(h.wall_ms(), h.counter(), device)
        }));
        Ok(Self {
            index: loaded.index,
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
        })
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
        let at = self.stamp(now_ms);
        let free_key = self.free_pin_key();
        self.update(id, |item| {
            let changed = item.with_pinned(pinned, at);
            match (pinned, changed.pin_key) {
                (true, None) => changed.with_pin_key(free_key),
                _ => changed,
            }
        })
    }

    /// Records that `id` was pasted, moving it to the top.
    ///
    /// # Errors
    ///
    /// [`EngineError::NotFound`] for an unknown id; storage failures.
    pub fn mark_used(&mut self, id: ItemId, now_ms: u64) -> Result<(), EngineError> {
        let at = self.stamp(now_ms);
        self.update(id, |item| item.touched(at))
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

    /// Deletes `id`; returns whether it existed.
    ///
    /// # Errors
    ///
    /// Storage failures.
    pub fn delete(&mut self, id: ItemId) -> Result<bool, EngineError> {
        let existed = self.store.delete(id)?;
        self.forget(&[id]);
        Ok(existed)
    }

    /// Deletes everything, or everything but the pinned items; returns how many were deleted.
    ///
    /// # Errors
    ///
    /// Storage failures.
    pub fn clear(&mut self, keep_pinned: bool) -> Result<usize, EngineError> {
        let deleted = self.store.clear(keep_pinned)?;
        let loaded = Loaded::from_store(&self.store)?;
        self.index = loaded.index;
        self.summaries = loaded.summaries;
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
        }
        self.pause = self.pause.settled(now_ms);
        Ok(self.next_tick())
    }

    /// The next time something is due: a sensitive item expires or a timed pause ends.
    pub(crate) fn next_tick(&self) -> Option<u64> {
        [self.next_expiry(), self.pause.wake_at()]
            .into_iter()
            .flatten()
            .min()
    }

    /// The earliest expiry of an unpinned sensitive item, from the in-memory summaries.
    fn next_expiry(&self) -> Option<u64> {
        self.summaries
            .values()
            .filter(|s| !s.pinned)
            .filter_map(|s| s.sensitive_until_ms)
            .min()
    }

    /// Validates, stores and applies `settings`; lowered limits take effect at once.
    ///
    /// # Errors
    ///
    /// [`EngineError::Setting`] for a value out of range (nothing changes); storage failures,
    /// among them `Corrupt` when the stored settings record is damaged (it is kept as it is).
    pub fn update_settings(&mut self, settings: Settings) -> Result<&Settings, EngineError> {
        let policy = settings.validated_policy()?;
        save_settings(&mut self.store, &settings, self.settings_damaged)?;
        let removed = self.store.apply_limits(&settings.limits())?;
        self.forget(&removed);
        if self.settings.restore_pins && !settings.restore_pins {
            self.forget_saved_pins()?;
        }
        self.policy = policy;
        self.settings = settings;
        Ok(&self.settings)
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

    /// Saves `item`, applies the limits and updates the in-memory state; returns the items the
    /// limits removed (which may include `item` itself).
    pub(crate) fn persist(&mut self, item: &Item) -> Result<Vec<ItemId>, EngineError> {
        let evicted = self.store.save(item, &self.settings.limits())?;
        self.remember(item);
        self.forget(&evicted);
        Ok(evicted)
    }

    pub(crate) fn remember(&mut self, item: &Item) {
        self.index.upsert(&IndexDoc::from_item(item));
        self.summaries.insert(item.id, ItemSummary::of(item));
    }

    pub(crate) fn forget(&mut self, ids: &[ItemId]) {
        for id in ids {
            self.index.remove(*id);
            self.summaries.remove(id);
        }
    }
}

/// The in-memory state built from storage one item at a time: only the index entry and the
/// summary of each item are kept, never its full content.
struct Loaded {
    index: SearchIndex,
    summaries: HashMap<ItemId, ItemSummary>,
    newest: Option<Hlc>,
    unreadable: usize,
}

impl Loaded {
    fn from_store(store: &Store) -> Result<Self, EngineError> {
        let mut loaded = Self {
            index: SearchIndex::new(),
            summaries: HashMap::new(),
            newest: None,
            unreadable: 0,
        };
        store.for_each(|read| match read {
            Ok(item) => {
                loaded.index.push(&IndexDoc::from_item(&item));
                loaded.summaries.insert(item.id, ItemSummary::of(&item));
                loaded.newest = loaded.newest.max(Some(item.last_used));
            }
            Err(_) => loaded.unreadable += 1,
        })?;
        Ok(loaded)
    }
}
