//! What the layer above sees of sync: the [`SessionHost`] callbacks and a [`PeerSender`] per connected peer.
//!
//! Everything reaches the host in order through one bounded queue. Its callbacks should return quickly; while
//! the queue is full, sessions stop reading from the network, so a slow host slows its peers down instead of
//! filling memory. Sending is bounded the same way: [`PeerSender::send`] waits for room, and
//! [`PeerSender::try_send`] says when there is none.

use std::collections::BTreeSet;

use tokio::sync::mpsc;
use zeroize::Zeroizing;

use super::SyncError;
use super::frame::MAX_BODY;
use super::tag_keys::TagKeyRing;
use crate::group::Group;
use crate::identity::DeviceId;

/// Items waiting for the host.
pub const HOST_QUEUE: usize = 64;
/// Application frames waiting to be sent to one peer.
pub const SEND_QUEUE: usize = 64;

/// Why a session ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndReason {
    /// Sync was stopped on this device.
    Stopped,
    /// This device was removed from the group.
    Removed,
    /// The peer is not a current member (any more).
    NotAMember,
    /// Another session with the same peer was kept.
    Duplicate,
    /// The session reached its age or data limit and is set up again.
    Rehandshake,
    /// Nothing arrived for too long.
    TimedOut,
    /// The connection broke.
    Lost,
    /// The peer sent something malformed or out of order.
    Protocol,
    /// No protocol version in common.
    VersionMismatch,
    /// The peer closed the session.
    ClosedByPeer,
    /// The layer above refused the session (it paused sync with the peer, or the peer misbehaved).
    Refused,
}

impl EndReason {
    pub(crate) const fn code(self) -> u8 {
        match self {
            Self::Stopped => 1,
            Self::Removed => 2,
            Self::NotAMember => 3,
            Self::Duplicate => 4,
            Self::Rehandshake => 5,
            Self::TimedOut => 6,
            Self::Lost => 7,
            Self::Protocol => 8,
            Self::VersionMismatch => 9,
            Self::ClosedByPeer => 10,
            Self::Refused => 11,
        }
    }
}

/// The layer above: told about peers, frames, and changes to the group and the tag keys, which it stores.
pub trait SessionHost: Send + Sync + 'static {
    /// A session with `peer` is up; frames can be sent to it.
    fn peer_up(&self, peer: DeviceId);
    /// The session with `peer` ended.
    fn peer_down(&self, peer: DeviceId, reason: EndReason);
    /// `peer`, proved by the handshake, sent `frame`.
    fn frame(&self, peer: DeviceId, frame: Zeroizing<Vec<u8>>);
    /// The group changed (events merged from a peer); `group` is the new value to keep.
    fn membership_changed(&self, group: &Group);
    /// This device was removed from the group by `by`. Sync stops; the group was handed over before.
    fn removed(&self, by: &BTreeSet<DeviceId>);
    /// The tag keys changed; `ring` is the new value to keep (it holds keys).
    fn tag_keys_changed(&self, ring: &TagKeyRing);
    /// A rotation of the tag key that a removal or the key's age called for failed with `error`; sync goes on
    /// with the current key and tries again at the next change. With [`SyncError::Exhausted`] it never
    /// succeeds: the devices must be paired again, so the person should be told. Ignored unless overridden.
    fn tag_key_rotation_failed(&self, error: SyncError) {
        let _ = error;
    }
}

/// One item for the host. A group or a ring comes with its version: the count of changes it follows.
pub(crate) enum Delivery {
    Up(DeviceId),
    Down(DeviceId, EndReason),
    Frame(DeviceId, Zeroizing<Vec<u8>>),
    Members(u64, Box<Group>),
    Removed(BTreeSet<DeviceId>),
    Keys(u64, Box<TagKeyRing>),
    RotationFailed(SyncError),
}

/// Hands queued items to the host, in order, until every sender is gone. A group or a ring older than
/// one already handed over is left out: two changes made at once may be queued in either order, and the
/// host stores what it is given.
pub(crate) async fn deliver(host: &dyn SessionHost, mut queue: mpsc::Receiver<Delivery>) {
    let (mut group_version, mut ring_version) = (0, 0);
    while let Some(item) = queue.recv().await {
        match item {
            Delivery::Up(peer) => host.peer_up(peer),
            Delivery::Down(peer, reason) => host.peer_down(peer, reason),
            Delivery::Frame(peer, frame) => host.frame(peer, frame),
            Delivery::Members(version, group) => {
                if version > group_version {
                    group_version = version;
                    host.membership_changed(&group);
                }
            }
            Delivery::Removed(by) => host.removed(&by),
            Delivery::Keys(version, ring) => {
                if version > ring_version {
                    ring_version = version;
                    host.tag_keys_changed(&ring);
                }
            }
            Delivery::RotationFailed(error) => host.tag_key_rotation_failed(error),
        }
    }
}

/// Why a frame was not queued.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SendError {
    /// The frame is larger than [`MAX_BODY`].
    #[error("the data is larger than a sync frame allows")]
    TooLarge,
    /// The queue is full; try again later.
    #[error("too much data is waiting to be sent to this device")]
    Full,
    /// The session ended.
    #[error("the device is no longer connected")]
    Closed,
}

/// Sends application frames to one connected peer.
#[derive(Debug, Clone)]
pub struct PeerSender {
    pub(crate) peer: DeviceId,
    pub(crate) queue: mpsc::Sender<Zeroizing<Vec<u8>>>,
}

impl PeerSender {
    /// The peer.
    #[must_use]
    pub fn peer(&self) -> DeviceId {
        self.peer
    }

    /// Queues `frame`, waiting while the queue is full.
    ///
    /// # Errors
    ///
    /// Returns [`SendError::TooLarge`] or [`SendError::Closed`].
    pub async fn send(&self, frame: Zeroizing<Vec<u8>>) -> Result<(), SendError> {
        if frame.len() > MAX_BODY {
            return Err(SendError::TooLarge);
        }
        self.queue.send(frame).await.map_err(|_| SendError::Closed)
    }

    /// Queues `frame` if there is room.
    ///
    /// # Errors
    ///
    /// Returns [`SendError::TooLarge`], [`SendError::Full`] or [`SendError::Closed`].
    pub fn try_send(&self, frame: Zeroizing<Vec<u8>>) -> Result<(), SendError> {
        if frame.len() > MAX_BODY {
            return Err(SendError::TooLarge);
        }
        self.queue.try_send(frame).map_err(|error| match error {
            mpsc::error::TrySendError::Full(_) => SendError::Full,
            mpsc::error::TrySendError::Closed(_) => SendError::Closed,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::session::testing::{NOW_MS, founded, two_members};

    /// A host that records the sizes of the groups and the epochs of the rings it is given.
    #[derive(Default)]
    struct Stored(Mutex<Vec<(usize, u32)>>);

    impl SessionHost for Stored {
        fn peer_up(&self, _: DeviceId) {}
        fn peer_down(&self, _: DeviceId, _: EndReason) {}
        fn frame(&self, _: DeviceId, _: Zeroizing<Vec<u8>>) {}
        fn removed(&self, _: &BTreeSet<DeviceId>) {}

        fn membership_changed(&self, group: &Group) {
            self.0.lock().unwrap().push((group.events().len(), 0));
        }

        fn tag_keys_changed(&self, ring: &TagKeyRing) {
            self.0.lock().unwrap().push((0, ring.current_epoch()));
        }
    }

    #[tokio::test]
    async fn an_older_group_or_ring_queued_after_a_newer_one_is_left_out() {
        let (older, founder) = founded();
        let (newer, _, _) = two_members();
        let ring = TagKeyRing::from_group(&older, NOW_MS);
        let (rotated, _) = ring.rotated(&founder, &older, NOW_MS).unwrap();
        let (queue, items) = mpsc::channel(8);
        for item in [
            Delivery::Members(2, Box::new(newer.clone())),
            Delivery::Members(1, Box::new(older.clone())),
            Delivery::Keys(2, Box::new(rotated)),
            Delivery::Keys(1, Box::new(ring)),
            Delivery::Members(3, Box::new(older.clone())),
        ] {
            queue.send(item).await.unwrap();
        }
        drop(queue);
        let host = Stored::default();

        deliver(&host, items).await;

        assert_eq!(
            *host.0.lock().unwrap(),
            vec![(newer.events().len(), 0), (0, 1), (older.events().len(), 0)]
        );
    }
}
