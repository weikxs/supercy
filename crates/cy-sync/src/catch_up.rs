//! Building a catch-up batch from this device's own operation log (M2, H5).
//!
//! Catch-up answers "everything after sequence number N". It always carries tombstones (kept
//! [`TOMBSTONE_RETENTION_MS`]) and the latest clear; items, uses only within
//! [`CATCH_UP_HORIZON_MS`] and at most the allowance for the peer (the newest first); for each
//! item only its latest pin and use; nothing about never-synced items.

use std::collections::BTreeSet;

use cy_model::ItemId;

use crate::limits::{
    CATCH_UP_HORIZON_MS, MAX_BATCH_OPS, MAX_MESSAGE_BYTES, TOMBSTONE_RETENTION_MS,
};
use crate::op::{OpBody, OpKind, SignedOp};
use crate::wire::CatchUpBatch;

/// Room in a batch for content; the rest of [`MAX_MESSAGE_BYTES`] is left for the envelope.
pub const MAX_BATCH_CONTENT_BYTES: usize = MAX_MESSAGE_BYTES / 4 * 3;
/// Bytes counted for each operation besides its content.
const OP_OVERHEAD_BYTES: usize = 256;

/// The batch answering a request for operations after `after_seq`, from this device's own log
/// (in any order), at `now_ms`. `max_items` is the peer's remaining allowance
/// ([`CatchUpAllowance`](crate::CatchUpAllowance)); `never_sync` tells whether an item is marked
/// never-sync now.
#[must_use]
pub fn build_catch_up(
    log: &[SignedOp],
    after_seq: u64,
    max_items: u64,
    now_ms: u64,
    never_sync: &dyn Fn(ItemId) -> bool,
) -> CatchUpBatch {
    let mut candidates: Vec<&SignedOp> = log.iter().filter(|op| op.seq > after_seq).collect();
    candidates.sort_by_key(|op| op.seq);
    let last_seq = candidates.last().map_or(after_seq, |op| op.seq);
    let superseded = superseded(&candidates);
    let sendable: Vec<&SignedOp> = candidates
        .into_iter()
        .filter(|op| !superseded.contains(&op.seq) && is_sendable(&op.body, now_ms, never_sync))
        .collect();
    let sendable = within_allowance(sendable, max_items);

    let mut ops = Vec::new();
    let mut bytes = 0usize;
    for op in sendable {
        let size = op_size(&op.body);
        let full = ops.len() >= MAX_BATCH_OPS
            || (!ops.is_empty() && bytes.saturating_add(size) > MAX_BATCH_CONTENT_BYTES);
        if full {
            // Everything before this operation has been considered.
            return CatchUpBatch {
                ops,
                through_seq: op.seq - 1,
                more: true,
            };
        }
        bytes = bytes.saturating_add(size);
        ops.push(op.clone());
    }
    CatchUpBatch {
        ops,
        through_seq: last_seq,
        more: false,
    }
}

/// Sequence numbers of operations a later one in `ops` makes pointless: earlier clears, and
/// earlier pins and uses of the same item.
fn superseded(ops: &[&SignedOp]) -> BTreeSet<u64> {
    let mut seen: BTreeSet<(OpKind, Option<ItemId>)> = BTreeSet::new();
    let mut superseded = BTreeSet::new();
    for op in ops.iter().rev() {
        let kind = op.body.kind();
        if !matches!(kind, OpKind::Clear | OpKind::Pin | OpKind::Touch) {
            continue;
        }
        if !seen.insert((kind, op.body.item())) {
            superseded.insert(op.seq);
        }
    }
    superseded
}

fn is_sendable(body: &OpBody, now_ms: u64, never_sync: &dyn Fn(ItemId) -> bool) -> bool {
    let reach = match body {
        OpBody::Push { .. } | OpBody::Touch { .. } => CATCH_UP_HORIZON_MS,
        _ => TOMBSTONE_RETENTION_MS,
    };
    let recent = body.stamp().wall_ms() >= now_ms.saturating_sub(reach);
    let hidden = match body {
        // A delete must go out even for an item that is never-sync now: that is how an item that
        // turned sensitive leaves the other devices.
        OpBody::Delete { .. } | OpBody::Clear { .. } => false,
        OpBody::Redirect { from, to, .. } => never_sync(*from) || never_sync(*to),
        OpBody::Push { id, .. } | OpBody::Touch { id, .. } | OpBody::Pin { id, .. } => {
            never_sync(*id)
        }
    };
    recent && !hidden
}

/// `ops` without the oldest pushes beyond `max_items`.
fn within_allowance(ops: Vec<&SignedOp>, max_items: u64) -> Vec<&SignedOp> {
    let pushes = ops.iter().filter(|op| is_push(op)).count();
    let allowed = usize::try_from(max_items).unwrap_or(usize::MAX);
    let mut skip = pushes.saturating_sub(allowed);
    ops.into_iter()
        .filter(|op| {
            if skip > 0 && is_push(op) {
                skip -= 1;
                false
            } else {
                true
            }
        })
        .collect()
}

fn is_push(op: &SignedOp) -> bool {
    op.body.kind() == OpKind::Push
}

fn op_size(body: &OpBody) -> usize {
    let content = match body {
        OpBody::Push { reps, .. } => reps.iter().map(cy_model::Representation::size).sum(),
        _ => 0,
    };
    content + OP_OVERHEAD_BYTES
}
