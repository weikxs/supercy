//! Hooks for tests of whole engines; not exported to the shells, hidden from the docs.

use crate::runtime::lock;
use crate::{MemoryNetwork, SupercyEngine};

#[doc(hidden)]
impl SupercyEngine {
    /// Pairs and syncs over `network` (loopback and in-process directories, short timers)
    /// instead of the network cards and mDNS. Call before pairing or switching sync on.
    pub fn use_memory_network(&self, network: &MemoryNetwork) {
        *lock(&self.core().hub.transport) = network.transport();
    }

    /// The port sync listens on now, if it listens.
    #[must_use]
    pub fn sync_listening_port(&self) -> Option<u16> {
        self.core().hub.node().and_then(|node| node.port())
    }

    /// Whether the sync runtime exists now.
    #[must_use]
    pub fn has_sync_runtime(&self) -> bool {
        self.core().hub.has_runtime()
    }
}
