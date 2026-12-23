//! Item operations and their signatures (H4): every change a device sends is signed by its author.

use cy_link::identity::verify;
use cy_link::{DeviceId, GroupId, Identity};
use cy_model::{Hlc, ItemId, Representation};

use crate::wire::encode_body;

/// Domain separation for operation signatures.
const OP_CONTEXT: &[u8] = b"supercy sync op v1";

/// One change to the history, as its author made it.
///
/// A device only sends its own operations: pushes of items copied on it, and its own uses,
/// deletes, clears, pins and redirects. Pushes never carry a fingerprint, the source app, file
/// references or a pinned flag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpBody {
    /// A new item copied on the author's device.
    Push {
        /// The item's id.
        id: ItemId,
        /// When it was last copied or pasted.
        last_used: Hlc,
        /// Its content, in paste-preference order.
        reps: Vec<Representation>,
    },
    /// The author copied or pasted an item again.
    Touch {
        /// The item.
        id: ItemId,
        /// When.
        last_used: Hlc,
    },
    /// The author deleted an item (a tombstone).
    Delete {
        /// The item.
        id: ItemId,
        /// When.
        at: Hlc,
    },
    /// The author cleared the history: unpinned items last used at or before `watermark` go.
    Clear {
        /// The newest last use that is cleared.
        watermark: Hlc,
    },
    /// The author pinned or unpinned an item.
    Pin {
        /// The item.
        id: ItemId,
        /// Pinned or not.
        pinned: bool,
        /// When.
        at: Hlc,
    },
    /// The author found that `from` has the same content as its item `to` and keeps `to`.
    Redirect {
        /// The id folded away.
        from: ItemId,
        /// The id kept.
        to: ItemId,
        /// When.
        at: Hlc,
    },
}

/// What kind of operation, for budgets and logs (never shows content).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OpKind {
    /// [`OpBody::Push`].
    Push,
    /// [`OpBody::Touch`].
    Touch,
    /// [`OpBody::Delete`].
    Delete,
    /// [`OpBody::Clear`].
    Clear,
    /// [`OpBody::Pin`].
    Pin,
    /// [`OpBody::Redirect`].
    Redirect,
}

impl OpBody {
    /// The operation's kind.
    #[must_use]
    pub const fn kind(&self) -> OpKind {
        match self {
            Self::Push { .. } => OpKind::Push,
            Self::Touch { .. } => OpKind::Touch,
            Self::Delete { .. } => OpKind::Delete,
            Self::Clear { .. } => OpKind::Clear,
            Self::Pin { .. } => OpKind::Pin,
            Self::Redirect { .. } => OpKind::Redirect,
        }
    }

    /// The author's clock stamp of the operation.
    #[must_use]
    pub const fn stamp(&self) -> Hlc {
        match self {
            Self::Push { last_used, .. } | Self::Touch { last_used, .. } => *last_used,
            Self::Delete { at, .. } | Self::Pin { at, .. } | Self::Redirect { at, .. } => *at,
            Self::Clear { watermark } => *watermark,
        }
    }

    /// The item the operation is about; `None` for a clear.
    #[must_use]
    pub const fn item(&self) -> Option<ItemId> {
        match self {
            Self::Push { id, .. }
            | Self::Touch { id, .. }
            | Self::Delete { id, .. }
            | Self::Pin { id, .. } => Some(*id),
            Self::Redirect { from, .. } => Some(*from),
            Self::Clear { .. } => None,
        }
    }

    /// Bytes of image content carried, for the image budget.
    #[must_use]
    pub fn image_bytes(&self) -> u64 {
        let Self::Push { reps, .. } = self else {
            return 0;
        };
        reps.iter()
            .filter_map(|rep| match rep {
                Representation::Image { bytes, .. } => u64::try_from(bytes.len()).ok(),
                _ => None,
            })
            .sum()
    }

    /// Whether the operation removes something: a delete, a clear, an unpin, or a redirect
    /// (which folds one local item away into another).
    #[must_use]
    pub const fn is_destructive(&self) -> bool {
        matches!(
            self,
            Self::Delete { .. }
                | Self::Clear { .. }
                | Self::Pin { pinned: false, .. }
                | Self::Redirect { .. }
        )
    }
}

/// An operation with its author, the author's sequence number and the author's signature.
///
/// Sequence numbers count each author's operations from 1, so a receiver can tell what it has
/// missed (catch-up asks for everything after the last number received).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedOp {
    /// The device that made the change.
    pub author: DeviceId,
    /// The author's sequence number for it.
    pub seq: u64,
    /// The change.
    pub body: OpBody,
    /// The author's Ed25519 signature over the group, author, number and change.
    pub signature: [u8; 64],
}

impl SignedOp {
    /// Signs `body` as `author`, operation number `seq` in group `group_id`.
    #[must_use]
    pub fn sign(author: &Identity, group_id: &GroupId, seq: u64, body: OpBody) -> Self {
        let device = author.device_id();
        let signature = author.sign(&signed_message(group_id, device, seq, &body));
        Self {
            author: device,
            seq,
            body,
            signature,
        }
    }

    /// Whether the signature is the author's, for this group.
    #[must_use]
    pub fn verify(&self, group_id: &GroupId) -> bool {
        let message = signed_message(group_id, self.author, self.seq, &self.body);
        verify(self.author, &message, &self.signature)
    }
}

/// What a signature covers: context, group, author, sequence number and the canonical CBOR of
/// the body.
fn signed_message(group_id: &GroupId, author: DeviceId, seq: u64, body: &OpBody) -> Vec<u8> {
    let body = encode_body(body);
    [
        OP_CONTEXT,
        group_id,
        &author.0,
        &seq.to_be_bytes(),
        body.as_slice(),
    ]
    .concat()
}

/// Numbers and signs this device's operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct OpAuthor {
    last_seq: u64,
}

impl OpAuthor {
    /// An author that has issued nothing yet.
    #[must_use]
    pub const fn new() -> Self {
        Self { last_seq: 0 }
    }

    /// An author that continues after operation `last_seq` (from the stored log).
    #[must_use]
    pub const fn resume(last_seq: u64) -> Self {
        Self { last_seq }
    }

    /// The last sequence number issued.
    #[must_use]
    pub const fn last_seq(&self) -> u64 {
        self.last_seq
    }

    /// The next operation, signed: the author after it, and the operation.
    #[must_use]
    pub fn issue(self, identity: &Identity, group_id: &GroupId, body: OpBody) -> (Self, SignedOp) {
        let seq = self.last_seq.saturating_add(1);
        (
            Self { last_seq: seq },
            SignedOp::sign(identity, group_id, seq, body),
        )
    }
}
