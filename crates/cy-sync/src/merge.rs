//! Merging verified operations into this device's history (H5, H6, M2).
//!
//! The decisions are pure: [`merge`] reads the history through a [`LocalView`] (which the engine
//! implements over its store) and returns [`Instruction`]s for the engine to apply.
//!
//! # The model
//!
//! Every local item has a sync state ([`ItemState`]): its last use (the largest seen), its
//! newest tombstone, and its pin register (last writer wins by clock stamp). The history also
//! has one clear watermark (the largest seen). Each of them only grows, so applying the same
//! operations in any order, any grouping and any number of times ends in the same state. An
//! item is shown when it was used after its newest tombstone (tombstones beat earlier updates)
//! and is either pinned or used after the clear watermark (a clear removes unpinned items at or
//! before it); otherwise it is soft-deleted, restorable for [`SOFT_DELETE_MS`].
//!
//! Ids never change content (H6a). Devices fingerprint with their own keys, so an item that
//! arrives with content this device already has is not imported: its id becomes an alias of
//! the local item, which keeps its own id and representations (H6b). Facts about an id that is
//! not known yet (an early use, delete or pin) are kept as [`Pending`] and joined when the item
//! arrives. Items this device evicted under its own limits are never imported again (M2).

use cy_link::DeviceId;
use cy_model::{Fingerprint, Hlc, ItemId, Representation};

use crate::content::ContentRejection;
use crate::limits::{MAX_PINNED, SOFT_DELETE_MS};
use crate::op::OpBody;
use crate::validate::{Rejection, VerifiedOp};

/// A pin register: pinned or not, and when that was decided. Ordered by stamp first, so the
/// larger of two registers is the last write.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PinState {
    /// When the pin was set or cleared.
    pub at: Hlc,
    /// Whether the item is pinned.
    pub pinned: bool,
}

/// The sync state of a local item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemState {
    /// The newest copy or paste on any device.
    pub last_used: Hlc,
    /// The newest tombstone, if any.
    pub deleted_at: Option<Hlc>,
    /// The pin register, if the item was ever pinned or unpinned.
    pub pin: Option<PinState>,
}

impl ItemState {
    /// A state with only a last use.
    #[must_use]
    pub const fn used(last_used: Hlc) -> Self {
        Self {
            last_used,
            deleted_at: None,
            pin: None,
        }
    }

    /// This state joined with `facts`: the larger last use and tombstone, the later pin.
    #[must_use]
    pub fn joined(self, facts: Pending) -> Self {
        Self {
            last_used: facts
                .last_used
                .map_or(self.last_used, |used| used.max(self.last_used)),
            deleted_at: self.deleted_at.max(facts.deleted_at),
            pin: self.pin.max(facts.pin),
        }
    }

    /// Whether the pin register says pinned.
    #[must_use]
    pub fn is_pinned(&self) -> bool {
        self.pin.is_some_and(|pin| pin.pinned)
    }

    /// Whether the item is shown, under the history's clear watermark.
    #[must_use]
    pub fn is_visible(&self, clear_watermark: Option<Hlc>) -> bool {
        let alive = self
            .deleted_at
            .is_none_or(|deleted| self.last_used > deleted);
        alive && (self.is_pinned() || clear_watermark.is_none_or(|clear| self.last_used > clear))
    }
}

/// Facts about an id: kept for ids not known here yet, and the unit every operation adds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Pending {
    /// The newest use seen.
    pub last_used: Option<Hlc>,
    /// The newest tombstone seen.
    pub deleted_at: Option<Hlc>,
    /// The newest pin register seen.
    pub pin: Option<PinState>,
}

impl Pending {
    /// A use at `at`.
    #[must_use]
    pub fn used(at: Hlc) -> Self {
        Self {
            last_used: Some(at),
            ..Self::default()
        }
    }

    /// Both sets of facts, the newest of each.
    #[must_use]
    pub fn joined(self, other: Self) -> Self {
        Self {
            last_used: self.last_used.max(other.last_used),
            deleted_at: self.deleted_at.max(other.deleted_at),
            pin: self.pin.max(other.pin),
        }
    }
}

impl From<ItemState> for Pending {
    fn from(state: ItemState) -> Self {
        Self {
            last_used: Some(state.last_used),
            deleted_at: state.deleted_at,
            pin: state.pin,
        }
    }
}

/// A local item as the merge sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalEntry {
    /// The local item's id (the one it is stored under).
    pub id: ItemId,
    /// Its fingerprint under this device's key.
    pub fingerprint: Fingerprint,
    /// Its sync state.
    pub state: ItemState,
    /// Whether its content is still here: `false` for a tombstone (a deleted item whose content
    /// is gone), `true` for a stored item, shown or soft-deleted.
    pub has_content: bool,
}

/// The history as the merge reads it. The engine implements it over its store; [`MemoryView`]
/// is a reference implementation.
///
/// [`MemoryView`]: crate::MemoryView
pub trait LocalView {
    /// The local item `id` names: its own id or an alias. Soft-deleted items are included;
    /// evicted ones are not.
    fn entry(&self, id: ItemId) -> Option<LocalEntry>;
    /// The local item with this fingerprint, soft-deleted ones included.
    fn find_by_fingerprint(&self, fingerprint: &Fingerprint) -> Option<LocalEntry>;
    /// The fingerprint of `reps` under this device's key.
    fn fingerprint(&self, reps: &[Representation]) -> Option<Fingerprint>;
    /// Facts kept for `id`, which names no local item yet.
    fn pending(&self, id: ItemId) -> Pending;
    /// Whether this device evicted the item `id` names under its own limits.
    fn is_evicted(&self, id: ItemId) -> bool;
    /// The history's clear watermark.
    fn clear_watermark(&self) -> Option<Hlc>;
    /// How many shown items are pinned.
    fn pinned_count(&self) -> usize;
    /// Shown, unpinned items last used at or before `watermark`.
    fn visible_unpinned_at_or_below(&self, watermark: Hlc) -> Vec<ItemId>;
}

/// A change for the engine to make, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Instruction {
    /// Store a new item from `author`. It is never pinned when it arrives (H5). Forget the
    /// pending facts of `id`.
    Insert {
        /// The item's id.
        id: ItemId,
        /// The device it came from.
        author: DeviceId,
        /// Its content, as checked and sanitized.
        reps: Vec<Representation>,
        /// Its fingerprint under this device's key.
        fingerprint: Fingerprint,
        /// Its sync state.
        state: ItemState,
    },
    /// `id` names local item `local` from now on (same content). Forget the pending facts of
    /// `id`.
    Alias {
        /// The remote id.
        id: ItemId,
        /// The local item.
        local: ItemId,
    },
    /// Set the sync state of local item `local`.
    SetState {
        /// The local item.
        local: ItemId,
        /// Its new state.
        state: ItemState,
    },
    /// Local item `from` has the same content as `into`: point `from` and its aliases at `into`
    /// and remove `from`.
    Fold {
        /// The item removed.
        from: ItemId,
        /// The item kept.
        into: ItemId,
    },
    /// Keep these facts for `id`, which names no local item yet.
    SetPending {
        /// The id.
        id: ItemId,
        /// All facts known for it.
        pending: Pending,
    },
    /// The history's new clear watermark.
    SetClearWatermark(Hlc),
    /// Soft-delete local item `local`: hide it, restorable until `restorable_until_ms`.
    Hide {
        /// The local item.
        local: ItemId,
        /// Until when it can be restored (milliseconds since the Unix epoch).
        restorable_until_ms: u64,
    },
    /// Show local item `local` again.
    Show {
        /// The local item.
        local: ItemId,
    },
}

/// What applying `op` to the history means, at this device's wall-clock time `now_ms`.
///
/// # Errors
///
/// [`Rejection::ContentChanged`] for a push whose content differs from the item it names,
/// [`Rejection::RedirectMismatch`] for a redirect between different contents,
/// [`Rejection::PinnedLimit`] for a pin past [`MAX_PINNED`], and an empty-content rejection when
/// no fingerprint can be computed.
pub fn merge(
    view: &impl LocalView,
    op: VerifiedOp,
    now_ms: u64,
) -> Result<Vec<Instruction>, Rejection> {
    let author = op.author;
    match op.body {
        OpBody::Push {
            id,
            last_used,
            reps,
        } => push(view, author, id, last_used, reps, now_ms),
        OpBody::Touch { id, last_used } => note(view, id, Pending::used(last_used), now_ms),
        OpBody::Delete { id, at } => note(
            view,
            id,
            Pending {
                deleted_at: Some(at),
                ..Pending::default()
            },
            now_ms,
        ),
        OpBody::Pin { id, pinned, at } => note(
            view,
            id,
            Pending {
                pin: Some(PinState { at, pinned }),
                ..Pending::default()
            },
            now_ms,
        ),
        OpBody::Clear { watermark } => Ok(clear(view, watermark, now_ms)),
        OpBody::Redirect { from, to, .. } => redirect(view, from, to, now_ms),
    }
}

fn push(
    view: &impl LocalView,
    author: DeviceId,
    id: ItemId,
    last_used: Hlc,
    reps: Vec<Representation>,
    now_ms: u64,
) -> Result<Vec<Instruction>, Rejection> {
    if view.is_evicted(id) {
        return Ok(Vec::new());
    }
    let fingerprint = view
        .fingerprint(&reps)
        .ok_or(Rejection::Content(ContentRejection::Empty))?;
    if let Some(entry) = view.entry(id) {
        if entry.fingerprint != fingerprint {
            return Err(Rejection::ContentChanged);
        }
        let state = entry.state.joined(Pending::used(last_used));
        return transition(view, &entry, state, now_ms);
    }
    let facts = view.pending(id).joined(Pending::used(last_used));
    if let Some(entry) = view.find_by_fingerprint(&fingerprint) {
        let mut out = vec![Instruction::Alias {
            id,
            local: entry.id,
        }];
        out.extend(transition_within_limit(
            view,
            &entry,
            entry.state.joined(facts),
            now_ms,
        ));
        return Ok(out);
    }
    let state = ItemState {
        last_used: facts.last_used.unwrap_or(last_used),
        deleted_at: facts.deleted_at,
        pin: None,
    };
    let mut out = vec![Instruction::Insert {
        id,
        author,
        reps,
        fingerprint,
        state,
    }];
    if !state.is_visible(view.clear_watermark()) {
        out.push(hide(id, now_ms));
    }
    if facts.pin.is_some() {
        // A pin that arrived before the item is applied as a pin of the stored item.
        let entry = LocalEntry {
            id,
            fingerprint,
            state,
            has_content: true,
        };
        let pinned = ItemState {
            pin: facts.pin,
            ..state
        };
        out.extend(transition_within_limit(view, &entry, pinned, now_ms));
    }
    Ok(out)
}

/// A use, delete or pin: joined into the item, or kept as pending facts.
fn note(
    view: &impl LocalView,
    id: ItemId,
    facts: Pending,
    now_ms: u64,
) -> Result<Vec<Instruction>, Rejection> {
    if view.is_evicted(id) {
        return Ok(Vec::new());
    }
    if let Some(entry) = view.entry(id) {
        return transition(view, &entry, entry.state.joined(facts), now_ms);
    }
    let pending = view.pending(id);
    let joined = pending.joined(facts);
    Ok(if joined == pending {
        Vec::new()
    } else {
        vec![Instruction::SetPending {
            id,
            pending: joined,
        }]
    })
}

fn clear(view: &impl LocalView, watermark: Hlc, now_ms: u64) -> Vec<Instruction> {
    if view
        .clear_watermark()
        .is_some_and(|current| current >= watermark)
    {
        return Vec::new();
    }
    let mut out = vec![Instruction::SetClearWatermark(watermark)];
    out.extend(
        view.visible_unpinned_at_or_below(watermark)
            .into_iter()
            .map(|local| hide(local, now_ms)),
    );
    out
}

/// Joins two local items with the same content, when both fingerprints agree (H6c). A redirect
/// naming an item this device does not have cannot be checked and changes nothing.
///
/// A redirect never folds an item that still has its content into a tombstone: the fold would
/// keep only the tombstone, so the content (even of a pinned item) would be gone for good, with
/// nothing to restore. That happens when content deleted here is copied again under a new id and
/// a peer redirects the new id onto the old one, by mistake or on purpose. Such a redirect
/// changes nothing; the item stays, and the two ids simply stay apart here.
fn redirect(
    view: &impl LocalView,
    from: ItemId,
    to: ItemId,
    now_ms: u64,
) -> Result<Vec<Instruction>, Rejection> {
    let (Some(source), Some(target)) = (view.entry(from), view.entry(to)) else {
        return Ok(Vec::new());
    };
    if source.id == target.id {
        return Ok(Vec::new());
    }
    if source.fingerprint != target.fingerprint {
        return Err(Rejection::RedirectMismatch);
    }
    if source.has_content && !target.has_content {
        return Ok(Vec::new());
    }
    let mut out = vec![Instruction::Fold {
        from: source.id,
        into: target.id,
    }];
    let state = target.state.joined(source.state.into());
    out.extend(transition_within_limit(view, &target, state, now_ms));
    Ok(out)
}

fn hide(local: ItemId, now_ms: u64) -> Instruction {
    Instruction::Hide {
        local,
        restorable_until_ms: now_ms.saturating_add(SOFT_DELETE_MS),
    }
}

/// The instructions that move `entry` to `state`: the new state, and a soft delete or restore
/// when its visibility changes.
fn transition(
    view: &impl LocalView,
    entry: &LocalEntry,
    state: ItemState,
    now_ms: u64,
) -> Result<Vec<Instruction>, Rejection> {
    if state == entry.state {
        return Ok(Vec::new());
    }
    if state.is_pinned() && !entry.state.is_pinned() && view.pinned_count() >= MAX_PINNED {
        return Err(Rejection::PinnedLimit);
    }
    let watermark = view.clear_watermark();
    let mut out = vec![Instruction::SetState {
        local: entry.id,
        state,
    }];
    match (
        entry.state.is_visible(watermark),
        state.is_visible(watermark),
    ) {
        (true, false) => out.push(hide(entry.id, now_ms)),
        (false, true) => out.push(Instruction::Show { local: entry.id }),
        _ => {}
    }
    Ok(out)
}

/// Like [`transition`], but when the pin would pass the limit the item keeps its old pin and
/// still takes the rest of the state: the content and its other facts must not be lost because
/// of the pinned limit.
fn transition_within_limit(
    view: &impl LocalView,
    entry: &LocalEntry,
    state: ItemState,
    now_ms: u64,
) -> Vec<Instruction> {
    transition(view, entry, state, now_ms).unwrap_or_else(|_| {
        let unpinned = ItemState {
            pin: entry.state.pin,
            ..state
        };
        // Keeping the old pin cannot pass the limit, so this succeeds.
        transition(view, entry, unpinned, now_ms).unwrap_or_default()
    })
}
