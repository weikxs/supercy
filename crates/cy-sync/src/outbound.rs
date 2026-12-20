//! What this device sends (M2, M4, T17, T18).
//!
//! A device sends only its own items and its own operations, never another device's items. An
//! item is marked never-sync when it is created sensitive or while recording is paused (a
//! screenshot then); it is never pushed, used, pinned or redirected on the wire, even later. An
//! item that turns sensitive later is deleted on the other devices. Pushes leave out file
//! references, the source app and images that are not PNG or JPEG or larger than
//! [`MAX_SYNC_IMAGE_BYTES`].

use cy_model::{Hlc, ImageFormat, Item, ItemId, Representation, Sensitivity};

use crate::limits::MAX_SYNC_IMAGE_BYTES;
use crate::op::OpBody;

/// Whether an item created now is never synced: it is sensitive, or recording is paused.
#[must_use]
pub const fn never_sync_at_creation(sensitivity: Sensitivity, recording_paused: bool) -> bool {
    matches!(sensitivity, Sensitivity::Sensitive { .. }) || recording_paused
}

/// What the engine knows about the item a change is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ItemFacts {
    /// Whether the item was copied on this device.
    pub own: bool,
    /// Whether the item is marked never-sync.
    pub never_sync: bool,
}

/// A change made on this device.
#[derive(Clone, Copy, Debug)]
pub enum LocalChange<'a> {
    /// A new item was copied here.
    Created(&'a Item),
    /// An item was copied again or pasted.
    Used {
        /// The item.
        id: ItemId,
        /// When.
        at: Hlc,
    },
    /// An item was deleted.
    Deleted {
        /// The item.
        id: ItemId,
        /// When.
        at: Hlc,
    },
    /// The history was cleared up to `watermark`.
    Cleared {
        /// The newest last use cleared.
        watermark: Hlc,
    },
    /// An item was pinned or unpinned.
    PinChanged {
        /// The item.
        id: ItemId,
        /// Pinned or not.
        pinned: bool,
        /// When.
        at: Hlc,
    },
    /// A synced item was found sensitive after all (a later copy of it was).
    BecameSensitive {
        /// The item.
        id: ItemId,
        /// When.
        at: Hlc,
    },
    /// A received item `remote` was folded into the local item `local` with the same content.
    Folded {
        /// The id received.
        remote: ItemId,
        /// The local item kept.
        local: ItemId,
        /// When.
        at: Hlc,
    },
}

/// The operation to send for `change`, if any. `facts` describe the item the change is about
/// (the local item for [`LocalChange::Folded`]) as it was before the change.
#[must_use]
pub fn outbound(change: LocalChange<'_>, facts: ItemFacts) -> Option<OpBody> {
    match change {
        LocalChange::Cleared { watermark } => Some(OpBody::Clear { watermark }),
        _ if facts.never_sync => None,
        LocalChange::Created(item) => push_for(item, facts),
        LocalChange::Used { id, at } => Some(OpBody::Touch { id, last_used: at }),
        LocalChange::Deleted { id, at } | LocalChange::BecameSensitive { id, at } => {
            Some(OpBody::Delete { id, at })
        }
        LocalChange::PinChanged { id, pinned, at } => Some(OpBody::Pin { id, pinned, at }),
        LocalChange::Folded { remote, local, at } => Some(OpBody::Redirect {
            from: remote,
            to: local,
            at,
        }),
    }
}

/// The push for a new item copied here, without what is never synced.
fn push_for(item: &Item, facts: ItemFacts) -> Option<OpBody> {
    if !facts.own || matches!(item.sensitivity, Sensitivity::Sensitive { .. }) {
        return None;
    }
    let reps: Vec<Representation> = item
        .reps
        .iter()
        .filter(|rep| is_synced(rep))
        .cloned()
        .collect();
    if reps.is_empty() {
        return None;
    }
    Some(OpBody::Push {
        id: item.id,
        last_used: item.last_used,
        reps,
    })
}

fn is_synced(rep: &Representation) -> bool {
    match rep {
        Representation::FileRef { .. } => false,
        Representation::Image { format, bytes, .. } => {
            matches!(format, ImageFormat::Png | ImageFormat::Jpeg)
                && bytes.len() <= MAX_SYNC_IMAGE_BYTES
        }
        Representation::PlainText(_)
        | Representation::RichText { .. }
        | Representation::Url { .. } => true,
    }
}
