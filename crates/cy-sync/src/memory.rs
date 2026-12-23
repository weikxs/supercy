//! An in-memory history that follows the merge's instructions: the reference for the engine's
//! implementation of [`LocalView`], and the history of the simulated devices in the tests.

use std::collections::{BTreeMap, BTreeSet};

use cy_link::DeviceId;
use cy_model::{Fingerprint, FingerprintKey, Hlc, ItemId, Representation};

use crate::merge::{Instruction, ItemState, LocalEntry, LocalView, Pending};

/// One item of a [`MemoryView`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryItem {
    /// The device whose push stored it.
    pub author: DeviceId,
    /// Its content.
    pub reps: Vec<Representation>,
    /// Its fingerprint under the view's key.
    pub fingerprint: Fingerprint,
    /// Its sync state.
    pub state: ItemState,
    /// Whether it is soft-deleted.
    pub hidden: bool,
}

/// A history kept in memory.
#[derive(Debug)]
pub struct MemoryView {
    key: FingerprintKey,
    items: BTreeMap<ItemId, MemoryItem>,
    aliases: BTreeMap<ItemId, ItemId>,
    pending: BTreeMap<ItemId, Pending>,
    evicted: BTreeSet<ItemId>,
    watermark: Option<Hlc>,
}

impl MemoryView {
    /// An empty history fingerprinting with `key`.
    #[must_use]
    pub fn new(key: FingerprintKey) -> Self {
        Self {
            key,
            items: BTreeMap::new(),
            aliases: BTreeMap::new(),
            pending: BTreeMap::new(),
            evicted: BTreeSet::new(),
            watermark: None,
        }
    }

    /// Applies the merge's instructions, in order.
    pub fn apply(&mut self, instructions: Vec<Instruction>) {
        for instruction in instructions {
            self.apply_one(instruction);
        }
    }

    fn apply_one(&mut self, instruction: Instruction) {
        match instruction {
            Instruction::Insert {
                id,
                author,
                reps,
                fingerprint,
                state,
            } => {
                self.pending.remove(&id);
                self.items.insert(
                    id,
                    MemoryItem {
                        author,
                        reps,
                        fingerprint,
                        state,
                        hidden: false,
                    },
                );
            }
            Instruction::Alias { id, local } => {
                self.pending.remove(&id);
                self.aliases.insert(id, local);
            }
            Instruction::SetState { local, state } => {
                if let Some(item) = self.items.get_mut(&local) {
                    item.state = state;
                }
            }
            Instruction::Fold { from, into } => {
                self.items.remove(&from);
                for target in self.aliases.values_mut() {
                    if *target == from {
                        *target = into;
                    }
                }
                self.aliases.insert(from, into);
            }
            Instruction::SetPending { id, pending } => {
                self.pending.insert(id, pending);
            }
            Instruction::SetClearWatermark(watermark) => self.watermark = Some(watermark),
            Instruction::Hide { local, .. } => self.set_hidden(local, true),
            Instruction::Show { local } => self.set_hidden(local, false),
        }
    }

    fn set_hidden(&mut self, local: ItemId, hidden: bool) {
        if let Some(item) = self.items.get_mut(&local) {
            item.hidden = hidden;
        }
    }

    /// Removes an item under this device's own limits and remembers it, so it is not imported
    /// again (M2).
    pub fn evict(&mut self, id: ItemId) {
        let Some(local) = self.local_id(id) else {
            return;
        };
        self.items.remove(&local);
        self.evicted.insert(local);
        let aliases: Vec<ItemId> = self
            .aliases
            .iter()
            .filter(|(_, target)| **target == local)
            .map(|(alias, _)| *alias)
            .collect();
        for alias in aliases {
            self.aliases.remove(&alias);
            self.evicted.insert(alias);
        }
    }

    /// The local item `id` names, if any.
    #[must_use]
    pub fn item(&self, id: ItemId) -> Option<&MemoryItem> {
        self.items.get(&self.local_id(id)?)
    }

    /// Every stored item with its id, soft-deleted ones included.
    #[must_use]
    pub fn items(&self) -> Vec<(ItemId, &MemoryItem)> {
        self.items.iter().map(|(id, item)| (*id, item)).collect()
    }

    /// The shown items with their ids.
    #[must_use]
    pub fn visible(&self) -> Vec<(ItemId, &MemoryItem)> {
        self.shown().collect()
    }

    fn shown(&self) -> impl Iterator<Item = (ItemId, &MemoryItem)> {
        self.items
            .iter()
            .filter(|(_, item)| !item.hidden)
            .map(|(id, item)| (*id, item))
    }

    /// The clear watermark.
    #[must_use]
    pub const fn watermark(&self) -> Option<Hlc> {
        self.watermark
    }

    fn local_id(&self, id: ItemId) -> Option<ItemId> {
        if self.items.contains_key(&id) {
            Some(id)
        } else {
            self.aliases.get(&id).copied()
        }
    }

    fn entry_of(id: ItemId, item: &MemoryItem) -> LocalEntry {
        LocalEntry {
            id,
            fingerprint: item.fingerprint,
            state: item.state,
            // This view keeps no tombstones: every item has its content.
            has_content: true,
        }
    }
}

impl LocalView for MemoryView {
    fn entry(&self, id: ItemId) -> Option<LocalEntry> {
        let local = self.local_id(id)?;
        self.items
            .get(&local)
            .map(|item| Self::entry_of(local, item))
    }

    fn find_by_fingerprint(&self, fingerprint: &Fingerprint) -> Option<LocalEntry> {
        self.items
            .iter()
            .find(|(_, item)| item.fingerprint == *fingerprint)
            .map(|(id, item)| Self::entry_of(*id, item))
    }

    fn fingerprint(&self, reps: &[Representation]) -> Option<Fingerprint> {
        Fingerprint::of(&self.key, reps)
    }

    fn pending(&self, id: ItemId) -> Pending {
        self.pending.get(&id).copied().unwrap_or_default()
    }

    fn is_evicted(&self, id: ItemId) -> bool {
        self.evicted.contains(&id)
    }

    fn clear_watermark(&self) -> Option<Hlc> {
        self.watermark
    }

    fn pinned_count(&self) -> usize {
        self.shown()
            .filter(|(_, item)| item.state.is_pinned())
            .count()
    }

    fn visible_unpinned_at_or_below(&self, watermark: Hlc) -> Vec<ItemId> {
        self.shown()
            .filter(|(_, item)| !item.state.is_pinned() && item.state.last_used <= watermark)
            .map(|(id, _)| id)
            .collect()
    }
}
