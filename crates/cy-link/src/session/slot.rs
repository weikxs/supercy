//! Time slots: the hour an announcement's names, port, nonce and device hint live for.

/// How long one slot lasts.
pub const SLOT_MS: u64 = 60 * 60 * 1000;

/// One hour since the Unix epoch, counted from zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Slot(pub u64);

impl Slot {
    /// The slot that holds `now_ms` (Unix milliseconds).
    #[must_use]
    pub const fn at(now_ms: u64) -> Self {
        Self(now_ms / SLOT_MS)
    }

    /// When the slot ends, in Unix milliseconds.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn end_ms(self) -> u64 {
        self.0.saturating_add(1).saturating_mul(SLOT_MS)
    }

    /// The slots whose hints are accepted during this one: the one before, this one and the next.
    #[must_use]
    pub fn accepted(self) -> Vec<Self> {
        let mut slots = vec![
            Self(self.0.saturating_sub(1)),
            self,
            Self(self.0.saturating_add(1)),
        ];
        slots.dedup();
        slots
    }

    /// Whether `other` is this slot or next to it.
    #[must_use]
    pub const fn is_near(self, other: Self) -> bool {
        self.0.abs_diff(other.0) <= 1
    }

    /// The slot as 8 bytes, big-endian, as hashed into hints and bound into handshakes.
    #[must_use]
    pub const fn to_bytes(self) -> [u8; 8] {
        self.0.to_be_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::{SLOT_MS, Slot};

    #[test]
    fn a_slot_is_one_hour_and_accepts_its_neighbours() {
        let slot = Slot::at(5 * SLOT_MS + 17);

        assert_eq!(slot, Slot(5));
        assert_eq!(slot.end_ms(), 6 * SLOT_MS);
        assert_eq!(slot.accepted(), vec![Slot(4), Slot(5), Slot(6)]);
        assert!(slot.is_near(Slot(4)) && slot.is_near(Slot(6)));
        assert!(!slot.is_near(Slot(7)) && !slot.is_near(Slot(3)));
        assert_eq!(Slot(0).accepted(), vec![Slot(0), Slot(1)]);
        assert_eq!(Slot(258).to_bytes(), [0, 0, 0, 0, 0, 0, 1, 2]);
    }
}
