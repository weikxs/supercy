//! Receiving from a peer: frames are decoded, operations pass the budgets, the checks and the
//! merge, and the merge's instructions are applied. The report tells the runtime what changed,
//! what to send back, and whether to close the session.

use std::collections::BTreeSet;

use cy_link::DeviceId;
use cy_model::ItemId;
use cy_store::{Record, Space};
use cy_sync::limits::MAX_WATERMARK_AHEAD_MS;
use cy_sync::{
    CatchUpBatch, CatchUpRequest, DecodeError, Delivery, Hello, Instruction, Message, OpBody,
    PauseReason, ReceiveContext, ReceiveCursor, Rejection, RequestAdmission, SeqCheck, SignedOp,
    merge, validate,
};
use zeroize::Zeroizing;

use super::apply::Applied;
use super::codec::{read_u64, u64_value};
use super::view::StoreView;
use crate::{Engine, EngineError};

/// How long after a budget ran out the operations it left for later are asked for again.
pub(crate) const THROTTLED_RETRY_MS: u64 = 2_000;
/// How long a catch-up request may go unanswered before a gap asks again.
pub(crate) const REQUEST_RETRY_MS: u64 = 10_000;

/// Why a session must close.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SyncFault {
    /// Sync is not set up, switched off or paused here.
    #[error("sync is not running on this device")]
    NotRunning,
    /// The peer is not a current member of the group.
    #[error("the device is not a member of the group")]
    NotMember,
    /// This device paused sync with the peer.
    #[error("sync with this device is paused: {0}")]
    Paused(PauseReason),
    /// A frame that is not a valid sync message.
    #[error("{0}")]
    Decode(DecodeError),
    /// No protocol version in common.
    #[error("the device speaks no sync protocol version this device speaks")]
    Version,
    /// The peer sent another device's operation (devices only send their own).
    #[error("the device forwarded another device's operation")]
    Forwarded,
    /// The peer asked for catch-up batches far faster than allowed (past
    /// [`cy_sync::budget::IGNORED_CATCH_UP_REQUESTS`]; requests just past
    /// [`cy_sync::budget::CATCH_UP_REQUESTS`] are only left unanswered).
    #[error("the device asked for its missed changes too often")]
    TooManyRequests,
    /// An operation only a faulty or malicious member sends.
    #[error("{0}")]
    Rejected(Rejection),
}

/// What receiving a frame did.
#[derive(Debug, Default)]
pub struct SyncReport {
    /// Items that arrived and are shown.
    pub added: Vec<ItemId>,
    /// Items changed, hidden or shown again.
    pub changed: Vec<ItemId>,
    /// Frames to send back to the peer, in order.
    pub replies: Vec<Zeroizing<Vec<u8>>>,
    /// Operations refused quietly (outside the horizon, over the pinned limit, filtered out).
    pub dropped: u32,
    /// Operations left for later because a budget ran out.
    pub throttled: u32,
    /// Deletes and clears left for later because they are stamped ahead of this device's clock
    /// (they are taken once it caught up; see [`Rejection::WatermarkAhead`]).
    pub deferred: u32,
    /// When to ask the peer again for what was left for later (throttled or deferred): the
    /// runtime then sends it [`Engine::sync_catch_up`], unless the session ended. `None` when
    /// nothing was left for later.
    pub retry_at_ms: Option<u64>,
    /// The peer was paused just now, and why (the user is told; the session closes).
    pub paused: Option<PauseReason>,
    /// The session must close, and why.
    pub fault: Option<SyncFault>,
}

impl SyncReport {
    /// Whether the runtime must close the session.
    #[must_use]
    pub fn closes_session(&self) -> bool {
        self.paused.is_some() || self.fault.is_some()
    }

    fn closed(fault: SyncFault) -> Self {
        Self {
            fault: Some(fault),
            ..Self::default()
        }
    }

    /// Asks for a retry at `at_ms`, or earlier if one was asked for already.
    fn retry_at(&mut self, at_ms: u64) {
        self.retry_at_ms = Some(self.retry_at_ms.map_or(at_ms, |earlier| earlier.min(at_ms)));
    }
}

/// What became of one operation.
enum Outcome {
    /// Applied, or dropped quietly: either way it is done with.
    Done,
    /// A budget ran out: not applied, try again later.
    Throttled,
    /// Close the session.
    Stop,
}

impl Engine {
    /// Receives one frame from `peer` (the session's authenticated device) at `now_ms`.
    ///
    /// # Errors
    ///
    /// Storage failures; what was applied before the failure stays applied.
    pub fn receive_sync(
        &mut self,
        peer: DeviceId,
        frame: &[u8],
        now_ms: u64,
    ) -> Result<SyncReport, EngineError> {
        let Some(sync) = self.sync.as_deref() else {
            return Ok(SyncReport::closed(SyncFault::NotRunning));
        };
        if !self.sync_running() {
            return Ok(SyncReport::closed(SyncFault::NotRunning));
        }
        if let Some(reason) = sync.paused_peers.get(&peer) {
            return Ok(SyncReport::closed(SyncFault::Paused(*reason)));
        }
        if !sync.group.members().is_member(peer) {
            return Ok(SyncReport::closed(SyncFault::NotMember));
        }
        let message = match Message::decode(frame) {
            Ok(message) => message,
            Err(error) => return Ok(SyncReport::closed(SyncFault::Decode(error))),
        };
        let mut report = SyncReport::default();
        let message = match message {
            Message::Chunk(chunk) => {
                let session = self.sync_mut()?.sessions.entry(peer).or_default();
                match session.reassembler.push(chunk) {
                    Ok(Some(Message::Chunk(_))) | Err(_) => {
                        report.fault = Some(SyncFault::Decode(DecodeError::Malformed));
                        return Ok(report);
                    }
                    Ok(Some(message)) => message,
                    Ok(None) => return Ok(report),
                }
            }
            message => message,
        };
        self.handle(peer, message, now_ms, &mut report)?;
        report.added.sort_unstable();
        report.added.dedup();
        report.changed.sort_unstable();
        report.changed.dedup();
        report
            .changed
            .retain(|id| report.added.binary_search(id).is_err());
        Ok(report)
    }

    fn handle(
        &mut self,
        peer: DeviceId,
        message: Message,
        now_ms: u64,
        report: &mut SyncReport,
    ) -> Result<(), EngineError> {
        match message {
            Message::Hello(hello) => {
                if Hello::new(0).common_version(&hello).is_none() {
                    report.fault = Some(SyncFault::Version);
                    return Ok(());
                }
                self.answer_catch_up(peer, hello.received_seq, now_ms, report)
            }
            Message::CatchUpRequest(CatchUpRequest { after_seq }) => {
                self.answer_catch_up(peer, after_seq, now_ms, report)
            }
            Message::Op(op) => self.receive_live(peer, op, now_ms, report),
            Message::CatchUpBatch(batch) => self.receive_batch(peer, batch, now_ms, report),
            Message::Chunk(_) => {
                report.fault = Some(SyncFault::Decode(DecodeError::Malformed));
                Ok(())
            }
        }
    }

    /// Answers a hello or catch-up request within the peer's request budget. Each answer reads
    /// this device's operation log under the engine lock and sends up to a full batch, so a
    /// request over the budget is left unanswered (an honest peer asks again a while later), and
    /// a peer that keeps asking far beyond it has its session closed.
    fn answer_catch_up(
        &mut self,
        peer: DeviceId,
        after_seq: u64,
        now_ms: u64,
        report: &mut SyncReport,
    ) -> Result<(), EngineError> {
        match self.sync_mut()?.requests.admit(peer, now_ms) {
            RequestAdmission::Answer => self.reply_catch_up(peer, after_seq, now_ms, report),
            RequestAdmission::Ignore => Ok(()),
            RequestAdmission::Refuse => {
                report.fault = Some(SyncFault::TooManyRequests);
                Ok(())
            }
        }
    }

    fn receive_live(
        &mut self,
        peer: DeviceId,
        op: SignedOp,
        now_ms: u64,
        report: &mut SyncReport,
    ) -> Result<(), EngineError> {
        if op.author != peer {
            report.fault = Some(SyncFault::Forwarded);
            return Ok(());
        }
        let cursor = self.cursor(peer)?;
        match cursor.check(peer, op.seq) {
            SeqCheck::Seen => Ok(()),
            SeqCheck::Gap { after } => {
                // One request at a time: a gap asks again only once its batch arrived, or the
                // request went unanswered for a while (the peer left it for later).
                let session = self.sync_mut()?.sessions.entry(peer).or_default();
                let waiting = session
                    .asked_at_ms
                    .is_some_and(|at| now_ms < at.saturating_add(REQUEST_RETRY_MS));
                if !waiting {
                    session.asked_at_ms = Some(now_ms);
                    push_frames(
                        report,
                        &Message::CatchUpRequest(CatchUpRequest { after_seq: after }),
                    );
                }
                Ok(())
            }
            SeqCheck::Next => {
                let seq = op.seq;
                if let Outcome::Done = self.receive_op(peer, op, Delivery::Live, now_ms, report)? {
                    self.save_cursor(peer, seq)?;
                }
                Ok(())
            }
        }
    }

    fn receive_batch(
        &mut self,
        peer: DeviceId,
        batch: CatchUpBatch,
        now_ms: u64,
        report: &mut SyncReport,
    ) -> Result<(), EngineError> {
        self.sync_mut()?
            .sessions
            .entry(peer)
            .or_default()
            .asked_at_ms = None;
        let mut through = self.cursor(peer)?.received(peer);
        for op in batch.ops {
            if op.author != peer {
                report.fault = Some(SyncFault::Forwarded);
                return self.save_cursor(peer, through);
            }
            if op.seq <= through {
                continue;
            }
            let seq = op.seq;
            match self.receive_op(peer, op, Delivery::CatchUp, now_ms, report)? {
                Outcome::Done => through = seq,
                // Everything before it was considered; it comes again in a later catch-up.
                Outcome::Throttled => return self.save_cursor(peer, seq - 1),
                Outcome::Stop => return self.save_cursor(peer, through),
            }
        }
        through = through.max(batch.through_seq);
        self.save_cursor(peer, through)?;
        if batch.more {
            self.sync_mut()?
                .sessions
                .entry(peer)
                .or_default()
                .asked_at_ms = Some(now_ms);
            push_frames(
                report,
                &Message::CatchUpRequest(CatchUpRequest { after_seq: through }),
            );
        }
        Ok(())
    }

    /// Budgets, checks, merge and apply for one operation of `peer`.
    fn receive_op(
        &mut self,
        peer: DeviceId,
        op: SignedOp,
        delivery: Delivery,
        now_ms: u64,
        report: &mut SyncReport,
    ) -> Result<Outcome, EngineError> {
        if self
            .sync_mut()?
            .inbound
            .admit(peer, &op.body, now_ms)
            .is_err()
        {
            report.throttled += 1;
            report.retry_at(now_ms.saturating_add(THROTTLED_RETRY_MS));
            return Ok(Outcome::Throttled);
        }
        let stamp = op.body.stamp();
        let verified = {
            let sync = self.sync.as_deref().ok_or(EngineError::SyncNotSetUp)?;
            let members = sync.group.members();
            let context = ReceiveContext {
                group_id: sync.group.group_id(),
                members: &members,
                policy: &self.policy,
                now_ms,
                delivery,
            };
            validate(op, &context)
        };
        let verified = match verified {
            Ok(verified) => verified,
            Err(rejection) if rejection.is_deferred() => {
                // Not applied and not advanced past: the batch stops here and the operation
                // comes again with the catch-up asked for once this clock has caught up.
                report.deferred += 1;
                report.retry_at(
                    stamp
                        .wall_ms()
                        .saturating_sub(MAX_WATERMARK_AHEAD_MS)
                        .max(now_ms.saturating_add(1)),
                );
                return Ok(Outcome::Throttled);
            }
            Err(rejection) => return Ok(rejected(rejection, report)),
        };
        if matches!(verified.body, OpBody::Clear { .. }) && !self.settings().sync_clear {
            report.dropped += 1;
            return Ok(Outcome::Done);
        }
        let destructive = verified.body.is_destructive();
        let is_redirect = matches!(verified.body, OpBody::Redirect { .. });
        let view = StoreView::new(&self.store, &self.summaries);
        let merged = merge(&view, verified, now_ms);
        view.finish()?;
        let instructions = match merged {
            Ok(instructions) => instructions,
            Err(rejection) => return Ok(rejected(rejection, report)),
        };
        // A redirect counts as destructive only when it folds an item away: honest devices send
        // one for every duplicate they find, and most of them change nothing here.
        let counts = destructive
            && (!is_redirect
                || instructions
                    .iter()
                    .any(|i| matches!(i, Instruction::Fold { .. })));
        let deletes = if counts {
            self.sync_mut()?.watch.note_destructive(peer, now_ms)
        } else {
            None
        };
        let pausing = deletes
            .map(|reason| self.pausing_write(peer, reason))
            .transpose()?;
        let applied = self.apply_instructions(instructions, Some(peer), pausing, now_ms)?;
        report.dropped += applied.refused_pending;
        // The clock follows the peer's stamp only as far as a delete may be ahead: a peer that
        // stamps a use minutes ahead must not drag this device's later deletes and clears that
        // far ahead, where every other device would hold them back. Local changes that must
        // order after a stamp further ahead (a delete after that item's last use) observe that
        // stamp themselves (`Engine::stamp_after`).
        let (clock, _) = self
            .clock
            .observe_bounded(stamp, now_ms, MAX_WATERMARK_AHEAD_MS);
        self.clock = clock;
        for (remote, local) in &applied.aliased {
            let at = self.stamp(now_ms);
            self.sync_folded(*remote, *local, at)?;
        }
        let inserted: BTreeSet<ItemId> = applied.inserted.iter().copied().collect();
        for id in &applied.touched {
            if inserted.contains(id) {
                report.added.push(*id);
            } else {
                report.changed.push(*id);
            }
        }
        report.added.retain(|id| self.summaries.contains_key(id));
        self.settle_pause(peer, deletes, &applied, now_ms, report)
    }

    /// Pauses `peer` when the operation just applied deleted (`deletes`) or pushed out too much
    /// of this device's own history.
    fn settle_pause(
        &mut self,
        peer: DeviceId,
        deletes: Option<PauseReason>,
        applied: &Applied,
        now_ms: u64,
        report: &mut SyncReport,
    ) -> Result<Outcome, EngineError> {
        let own_evicted = applied.evicted.iter().filter(|e| !e.remote).count();
        // Counting what is left scans the history: only when this operation pushed some out.
        let own_remaining = if own_evicted > 0 {
            Some(self.store.own_shown_count()?)
        } else {
            None
        };
        let sync = self.sync_mut()?;
        let evictions = own_remaining.and_then(|remaining| {
            let evicted = u64::try_from(own_evicted).unwrap_or(u64::MAX);
            sync.watch.note_evictions(peer, evicted, remaining, now_ms)
        });
        if let Some(reason) = deletes {
            // Stored with the operation that made it.
            sync.paused_peers.insert(peer, reason);
            report.paused = Some(reason);
            return Ok(Outcome::Stop);
        }
        if let Some(reason) = evictions {
            // Known only once the operation was applied: stored first, then taken.
            report.paused = Some(reason);
            let stored = self.pausing_write(peer, reason)?;
            self.store.apply_sync(vec![stored], None)?;
            self.sync_mut()?.paused_peers.insert(peer, reason);
            return Ok(Outcome::Stop);
        }
        Ok(Outcome::Done)
    }

    /// How far `peer`'s operations have arrived, as stored.
    pub(crate) fn cursor(&self, peer: DeviceId) -> Result<ReceiveCursor, EngineError> {
        let key = self.store.blind(&peer.0);
        let received = match self.store.record(Space::Cursor, &key)? {
            Some(value) => read_u64(&value)?,
            None => 0,
        };
        Ok(ReceiveCursor::new().advanced(peer, received))
    }

    fn save_cursor(&mut self, peer: DeviceId, seq: u64) -> Result<(), EngineError> {
        if seq <= self.cursor(peer)?.received(peer) {
            return Ok(());
        }
        let record = Record {
            space: Space::Cursor,
            key: self.store.blind(&peer.0).to_vec(),
            link: None,
            until_ms: None,
            value: u64_value(seq),
        };
        self.store
            .apply_sync(vec![cy_store::SyncWrite::Put(record)], None)?;
        Ok(())
    }
}

/// Notes a rejected operation: a protocol error closes the session, anything else is dropped.
fn rejected(rejection: Rejection, report: &mut SyncReport) -> Outcome {
    if rejection.is_protocol_error() {
        report.fault = Some(SyncFault::Rejected(rejection));
        Outcome::Stop
    } else {
        report.dropped += 1;
        Outcome::Done
    }
}

/// Adds the frames of `message` to the replies.
pub(crate) fn push_frames(report: &mut SyncReport, message: &Message) {
    // Requests are a few bytes; a batch is kept under the message limit when it is built.
    if let Ok(frames) = message.frames() {
        report.replies.extend(frames);
    }
}
