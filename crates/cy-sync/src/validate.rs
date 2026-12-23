//! Checks on every received operation before it is merged (H4, M1, M2, M4, T11, T17).

use cy_filter::FilterPolicy;
use cy_link::identity::device_tag;
use cy_link::{DeviceId, GroupId, Membership};
use cy_model::{Hlc, MAX_HLC_COUNTER};

use crate::content::{ContentRejection, check_content};
use crate::limits::{
    CATCH_UP_HORIZON_MS, MAX_ITEM_AHEAD_MS, MAX_WATERMARK_AHEAD_MS, TOMBSTONE_RETENTION_MS,
};
use crate::op::{OpBody, SignedOp};

/// Who belongs to the group now. [`Membership`] implements it; tests use their own.
pub trait MemberCheck {
    /// Whether `device` is a current member (not removed, not waiting in quarantine).
    fn is_member(&self, device: DeviceId) -> bool;
}

impl MemberCheck for Membership {
    fn is_member(&self, device: DeviceId) -> bool {
        Self::is_member(self, device)
    }
}

/// How an operation arrived.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// Sent as it happened.
    Live,
    /// In a catch-up batch, which reaches back only [`CATCH_UP_HORIZON_MS`] for items.
    CatchUp,
}

/// What the receiver checks an operation against.
#[derive(Clone, Copy)]
pub struct ReceiveContext<'a> {
    /// The group the session belongs to.
    pub group_id: &'a GroupId,
    /// The current members.
    pub members: &'a dyn MemberCheck,
    /// This device's own filter settings (the parts that do not depend on the source app).
    pub policy: &'a FilterPolicy,
    /// This device's wall clock, in milliseconds since the Unix epoch.
    pub now_ms: u64,
    /// How the operation arrived.
    pub delivery: Delivery,
}

/// Why a received operation is not merged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Rejection {
    /// The author is not a current member.
    #[error("the author is not a member of the group")]
    NotMember,
    /// The signature is not the author's.
    #[error("the operation's signature is invalid")]
    BadSignature,
    /// A clock stamp that is not the author's.
    #[error("the operation carries another device's clock stamp")]
    ForeignStamp,
    /// An item operation stamped more than [`MAX_ITEM_AHEAD_MS`] ahead of this device's clock.
    #[error("the operation is stamped too far in the future")]
    StampAhead,
    /// A delete or clear stamped more than [`MAX_WATERMARK_AHEAD_MS`] (but at most
    /// [`MAX_ITEM_AHEAD_MS`]) ahead of this device's clock. Not a protocol error: an honest
    /// device stamps a delete that far ahead when its clock runs ahead of this one, or when the
    /// delete must order after an item use another device stamped ahead. The receiver leaves it
    /// for later (its sequence number is not advanced) and takes it once this device's clock has
    /// caught up, so it is neither applied early nor lost.
    #[error("the delete or clear is stamped too far in the future")]
    WatermarkAhead,
    /// A clock counter of 2^16 or more.
    #[error("the operation's clock counter is out of range")]
    CounterOverflow,
    /// A catch-up item older than the catch-up horizon, or a tombstone older than the retention.
    #[error("the operation is older than catch-up reaches")]
    OutsideHorizon,
    /// The content is refused.
    #[error("{0}")]
    Content(ContentRejection),
    /// A push for a known id whose content differs (ids are immutable).
    #[error("the item's content changed")]
    ContentChanged,
    /// A redirect between items whose contents differ.
    #[error("the redirect joins different contents")]
    RedirectMismatch,
    /// Pinning would pass the pinned limit.
    #[error("too many pinned items")]
    PinnedLimit,
}

impl Rejection {
    /// Whether only a faulty or malicious member sends this: the session stops and the reason is
    /// shown on the devices page. Other rejections drop the operation quietly, except
    /// [`Rejection::is_deferred`] ones, which are taken later.
    #[must_use]
    pub const fn is_protocol_error(self) -> bool {
        match self {
            Self::Content(content) => content.is_protocol_error(),
            Self::OutsideHorizon | Self::PinnedLimit | Self::WatermarkAhead => false,
            Self::NotMember
            | Self::BadSignature
            | Self::ForeignStamp
            | Self::StampAhead
            | Self::CounterOverflow
            | Self::ContentChanged
            | Self::RedirectMismatch => true,
        }
    }

    /// Whether the operation is left for later rather than dropped: it is not applied now and
    /// its sequence number is not advanced, so catch-up brings it again.
    #[must_use]
    pub const fn is_deferred(self) -> bool {
        matches!(self, Self::WatermarkAhead)
    }
}

/// An operation that passed every check, with its content as it is kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedOp {
    /// The author.
    pub author: DeviceId,
    /// The author's sequence number.
    pub seq: u64,
    /// The change, with links, rich text and image sizes made safe.
    pub body: OpBody,
}

impl VerifiedOp {
    /// One of this device's own operations, which needs no checks.
    #[must_use]
    pub fn own(op: SignedOp) -> Self {
        Self {
            author: op.author,
            seq: op.seq,
            body: op.body,
        }
    }
}

/// Checks a received operation: the author is a member and signed it, its stamp is the author's
/// and not too far ahead of this device's wall clock, its counter is in range, a catch-up item is
/// within the horizon, and its content passes the content rules and this device's own filters.
///
/// # Errors
///
/// The first [`Rejection`] found.
pub fn validate(op: SignedOp, context: &ReceiveContext<'_>) -> Result<VerifiedOp, Rejection> {
    if !context.members.is_member(op.author) {
        return Err(Rejection::NotMember);
    }
    if !op.verify(context.group_id) {
        return Err(Rejection::BadSignature);
    }
    check_stamp(op.author, &op.body, context)?;
    let body = match op.body {
        OpBody::Push {
            id,
            last_used,
            reps,
        } => OpBody::Push {
            id,
            last_used,
            reps: check_content(reps, context.policy).map_err(Rejection::Content)?,
        },
        other => other,
    };
    Ok(VerifiedOp {
        author: op.author,
        seq: op.seq,
        body,
    })
}

fn check_stamp(
    author: DeviceId,
    body: &OpBody,
    context: &ReceiveContext<'_>,
) -> Result<(), Rejection> {
    let stamp: Hlc = body.stamp();
    if stamp.device() != device_tag(author) {
        return Err(Rejection::ForeignStamp);
    }
    if stamp.counter() > MAX_HLC_COUNTER {
        return Err(Rejection::CounterOverflow);
    }
    // No honest device stamps anything further ahead than item operations may be: its clock
    // adopts at most a few seconds of a peer's time, and a delete that must follow an item's
    // (accepted) last use is at most that far ahead.
    if stamp.wall_ms() > context.now_ms.saturating_add(MAX_ITEM_AHEAD_MS) {
        return Err(Rejection::StampAhead);
    }
    // A delete or clear stamped in the future would beat every use until then (and a clear
    // would sweep away what is copied meanwhile), so it is not applied early. It is not refused
    // either: it waits until this device's clock is within the bound (see `WatermarkAhead`).
    let is_watermark = matches!(body, OpBody::Delete { .. } | OpBody::Clear { .. });
    if is_watermark && stamp.wall_ms() > context.now_ms.saturating_add(MAX_WATERMARK_AHEAD_MS) {
        return Err(Rejection::WatermarkAhead);
    }
    if context.delivery == Delivery::CatchUp {
        // Items reach back a day; tombstones, clears, pins and redirects as long as tombstones
        // are kept, so a device that was away longer still converges on them.
        let reach = if matches!(body, OpBody::Push { .. } | OpBody::Touch { .. }) {
            CATCH_UP_HORIZON_MS
        } else {
            TOMBSTONE_RETENTION_MS
        };
        if stamp.wall_ms() < context.now_ms.saturating_sub(reach) {
            return Err(Rejection::OutsideHorizon);
        }
    }
    Ok(())
}
