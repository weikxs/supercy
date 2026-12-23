//! Sending to a peer: the hello that opens a session, catch-up batches from this device's log
//! (within each peer's daily allowance), and live operations as they are logged.

use std::collections::BTreeSet;

use cy_link::DeviceId;
use cy_model::ItemId;
use cy_store::{Record, Space, SyncWrite};
use cy_sync::limits::DAY_MS;
use cy_sync::{CatchUpAllowance, CatchUpRequest, Message, OpBody, SignedOp, build_catch_up};
use zeroize::Zeroizing;

use super::Session;
use super::codec::{allowance_value, op_key, read_allowance, read_op};
use super::receive::{SyncReport, push_frames};
use crate::{Engine, EngineError};

/// Frames to send, in order.
pub type Frames = Vec<Zeroizing<Vec<u8>>>;

fn frames(message: &Message) -> Frames {
    // Hellos and single operations are below the message limit: an operation carries at most
    // one synced image.
    message.frames().unwrap_or_default()
}

/// The items whose never-sync mark decides whether `body` may be sent (deletes and clears always
/// may).
fn items_of(body: &OpBody) -> Vec<ItemId> {
    match body {
        OpBody::Delete { .. } | OpBody::Clear { .. } => Vec::new(),
        OpBody::Redirect { from, to, .. } => vec![*from, *to],
        OpBody::Push { id, .. } | OpBody::Touch { id, .. } | OpBody::Pin { id, .. } => vec![*id],
    }
}

/// Whether a logged operation may go out live: nothing about an item that is never synced now,
/// except deletes and clears.
fn sendable(body: &OpBody, never_sync: &BTreeSet<ItemId>) -> bool {
    match body {
        OpBody::Delete { .. } | OpBody::Clear { .. } => true,
        OpBody::Redirect { from, to, .. } => !never_sync.contains(from) && !never_sync.contains(to),
        OpBody::Push { id, .. } | OpBody::Touch { id, .. } | OpBody::Pin { id, .. } => {
            !never_sync.contains(id)
        }
    }
}

impl Engine {
    /// Opens a session with `peer`: the hello to send first, saying how far `peer`'s operations
    /// have arrived. The peer answers with a catch-up batch.
    ///
    /// # Errors
    ///
    /// [`EngineError::SyncNotSetUp`]; storage failures.
    pub fn sync_hello(&mut self, peer: DeviceId) -> Result<Frames, EngineError> {
        let cursor = self.cursor(peer)?;
        self.sync_mut()?.sessions.insert(peer, Session::default());
        Ok(frames(&Message::Hello(cursor.hello_for(peer))))
    }

    /// A catch-up request for what `peer` sent that is not taken here yet, to send it at the
    /// time a report asked for ([`SyncReport::retry_at_ms`]); empty without a session with it.
    ///
    /// # Errors
    ///
    /// Storage failures.
    pub fn sync_catch_up(&mut self, peer: DeviceId, now_ms: u64) -> Result<Frames, EngineError> {
        let after_seq = self.cursor(peer)?.received(peer);
        let Some(session) = self
            .sync
            .as_deref_mut()
            .and_then(|sync| sync.sessions.get_mut(&peer))
        else {
            return Ok(Vec::new());
        };
        session.asked_at_ms = Some(now_ms);
        Ok(frames(&Message::CatchUpRequest(CatchUpRequest {
            after_seq,
        })))
    }

    /// The session with `peer` ended.
    pub fn sync_session_closed(&mut self, peer: DeviceId) {
        if let Some(sync) = self.sync.as_deref_mut() {
            sync.sessions.remove(&peer);
        }
    }

    /// Resumes sync with a peer this device paused (after the user looked at why).
    ///
    /// # Errors
    ///
    /// Storage failures; the peer stays paused then.
    pub fn resume_peer(&mut self, peer: DeviceId) -> Result<(), EngineError> {
        let Some(sync) = self.sync.as_deref_mut() else {
            return Ok(());
        };
        let Some(reason) = sync.paused_peers.remove(&peer) else {
            return Ok(());
        };
        if let Err(error) = self.save_paused_peers() {
            if let Some(sync) = self.sync.as_deref_mut() {
                sync.paused_peers.insert(peer, reason);
            }
            return Err(error);
        }
        Ok(())
    }

    /// Peers this device paused, and why.
    #[must_use]
    pub fn paused_peers(&self) -> Vec<(DeviceId, cy_sync::PauseReason)> {
        self.sync.as_deref().map_or_else(Vec::new, |sync| {
            sync.paused_peers
                .iter()
                .map(|(peer, reason)| (*peer, *reason))
                .collect()
        })
    }

    /// This device's operations that `peer` has not been sent in this session, as frames. Empty
    /// until the peer's hello arrived, and while sync is not running.
    ///
    /// # Errors
    ///
    /// Storage failures.
    pub fn sync_outbox(&mut self, peer: DeviceId) -> Result<Frames, EngineError> {
        if !self.sync_running() {
            return Ok(Vec::new());
        }
        let Some(sent) = self
            .sync
            .as_deref()
            .and_then(|sync| sync.sessions.get(&peer))
            .and_then(|session| session.sent_through)
        else {
            return Ok(Vec::new());
        };
        let log = self.log_after(sent)?;
        let Some(last) = log.last().map(|op| op.seq) else {
            return Ok(Vec::new());
        };
        let never_sync = self.never_sync_in(&log)?;
        let mut out = Vec::new();
        for op in log {
            if sendable(&op.body, &never_sync) {
                out.extend(frames(&Message::Op(op)));
            }
        }
        if let Some(session) = self.sync_mut()?.sessions.get_mut(&peer) {
            session.sent_through = Some(last);
        }
        Ok(out)
    }

    /// Answers `peer`'s hello or request for operations after `after_seq` with a catch-up batch.
    pub(crate) fn reply_catch_up(
        &mut self,
        peer: DeviceId,
        after_seq: u64,
        now_ms: u64,
        report: &mut SyncReport,
    ) -> Result<(), EngineError> {
        let log = self.log_after(after_seq)?;
        let never_sync = self.never_sync_in(&log)?;
        let key = self.store.blind(&peer.0);
        let mut sent: Vec<(u64, u64)> = match self.store.record(Space::Allowance, &key)? {
            Some(value) => read_allowance(&value)?,
            None => Vec::new(),
        };
        sent.retain(|(at, _)| at.saturating_add(DAY_MS) > now_ms);
        let mut allowance = CatchUpAllowance::default();
        for (at, items) in &sent {
            allowance.record(peer, *items, *at);
        }
        let remaining = allowance.remaining(peer, now_ms);
        let batch = build_catch_up(&log, after_seq, remaining, now_ms, &|id| {
            never_sync.contains(&id)
        });
        let pushes = batch
            .ops
            .iter()
            .filter(|op| matches!(op.body, OpBody::Push { .. }))
            .count();
        if pushes > 0 {
            sent.push((now_ms, u64::try_from(pushes).unwrap_or(u64::MAX)));
            let record = Record {
                space: Space::Allowance,
                key: key.to_vec(),
                link: None,
                until_ms: Some(now_ms.saturating_add(DAY_MS)),
                value: allowance_value(&sent)?,
            };
            self.store.apply_sync(vec![SyncWrite::Put(record)], None)?;
        }
        let (through, more) = (batch.through_seq, batch.more);
        let session = self.sync_mut()?.sessions.entry(peer).or_default();
        if !more {
            // Live operations follow once catch-up is complete, so they never bypass its limits.
            session.sent_through = Some(session.sent_through.map_or(through, |s| s.max(through)));
        }
        push_frames(report, &Message::CatchUpBatch(batch));
        Ok(())
    }

    /// The items of `log` that are never synced, each looked up by its id: a batch is about a
    /// few items, the history can hold thousands.
    fn never_sync_in(&self, log: &[SignedOp]) -> Result<BTreeSet<ItemId>, EngineError> {
        let ids: BTreeSet<ItemId> = log.iter().flat_map(|op| items_of(&op.body)).collect();
        Ok(self.store.never_sync_among(ids)?)
    }

    /// This device's logged operations after `after_seq`, in order.
    fn log_after(&self, after_seq: u64) -> Result<Vec<SignedOp>, EngineError> {
        self.store
            .records_after(Space::OwnOp, &op_key(after_seq))?
            .iter()
            .map(|(_, value)| read_op(value))
            .collect()
    }
}
