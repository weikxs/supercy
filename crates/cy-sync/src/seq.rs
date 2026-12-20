//! How far each peer's operations have arrived (M2): per-author sequence numbers, not clock
//! watermarks, so nothing an author sent is skipped because of its stamp.

use std::collections::BTreeMap;

use cy_link::DeviceId;

use crate::wire::Hello;

/// Where an operation's sequence number stands against what arrived before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeqCheck {
    /// The next number: apply it, then advance.
    Next,
    /// Already received.
    Seen,
    /// Numbers are missing in between: ask for everything after `after`.
    Gap {
        /// The last number received without a gap.
        after: u64,
    },
}

/// The last sequence number received without a gap from each author.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReceiveCursor {
    received: BTreeMap<DeviceId, u64>,
}

impl ReceiveCursor {
    /// A cursor that has received nothing.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The last number received from `author` without a gap (0 for none).
    #[must_use]
    pub fn received(&self, author: DeviceId) -> u64 {
        self.received.get(&author).copied().unwrap_or(0)
    }

    /// Where `seq` from `author` stands.
    #[must_use]
    pub fn check(&self, author: DeviceId, seq: u64) -> SeqCheck {
        let last = self.received(author);
        if seq <= last {
            SeqCheck::Seen
        } else if seq == last + 1 {
            SeqCheck::Next
        } else {
            SeqCheck::Gap { after: last }
        }
    }

    /// The cursor with `author` received through `seq` (never moving back).
    #[must_use]
    pub fn advanced(mut self, author: DeviceId, seq: u64) -> Self {
        let entry = self.received.entry(author).or_insert(0);
        *entry = (*entry).max(seq);
        self
    }

    /// The hello to send `peer`: this version, and how far its operations arrived.
    #[must_use]
    pub fn hello_for(&self, peer: DeviceId) -> Hello {
        Hello::new(self.received(peer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PEER: DeviceId = DeviceId([3; 32]);

    #[test]
    fn numbers_are_checked_against_the_last_one_received() {
        let cursor = ReceiveCursor::new().advanced(PEER, 2);

        assert_eq!(cursor.check(PEER, 1), SeqCheck::Seen);
        assert_eq!(cursor.check(PEER, 2), SeqCheck::Seen);
        assert_eq!(cursor.check(PEER, 3), SeqCheck::Next);
        assert_eq!(cursor.check(PEER, 7), SeqCheck::Gap { after: 2 });
        assert_eq!(cursor.check(DeviceId([4; 32]), 1), SeqCheck::Next);
    }

    #[test]
    fn the_cursor_never_moves_back() {
        let cursor = ReceiveCursor::new().advanced(PEER, 5).advanced(PEER, 3);

        assert_eq!(cursor.received(PEER), 5);
        assert_eq!(cursor.hello_for(PEER).received_seq, 5);
    }
}
