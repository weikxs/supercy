//! Supercy history sync: what devices send each other, how it is checked, and how it is merged.
//!
//! Everything here is pure: no networking, threads, clocks or storage. Time is passed in, the
//! history is read through [`LocalView`], and decisions come back as values for the engine to
//! apply. The session that carries the messages lives in `cy-link`.
//!
//! - [`op`]: the operations a device signs and sends — pushes of its own items and its own uses,
//!   deletes, clears, pins and redirects — each signed by its author's Ed25519 key (H4).
//! - [`wire`]: the versioned CBOR messages, their strict decoder (frame size, nesting and length
//!   limits) and chunking of messages larger than a frame.
//! - [`validate`] and [`content`]: checks on every received operation: membership, signature,
//!   clock stamps against this device's wall clock (M1), content rules (M4, T11) and this
//!   device's own filters (T17). [`sanitize`] makes received HTML and RTF load nothing (M3).
//! - [`merge`]: the merge rules over a [`LocalView`] (H5, H6, M2), with [`MemoryView`] as a
//!   reference implementation.
//! - [`budget`]: inbound budgets per peer and overall, and the signals that pause a peer (H5,
//!   T10). [`seq`]: per-peer receive cursors.
//! - [`outbound`] and [`catch_up`]: what this device sends for a local change, and catch-up
//!   batches from its own log (M2, M4, T18).

pub mod budget;
pub mod catch_up;
pub mod content;
pub mod limits;
pub mod memory;
pub mod merge;
pub mod op;
pub mod outbound;
pub mod sanitize;
pub mod seq;
pub mod validate;
pub mod wire;

pub use budget::{
    CatchUpAllowance, CatchUpRequests, InboundBudget, OverBudget, PauseReason, PauseWatch,
    RequestAdmission,
};
pub use catch_up::build_catch_up;
pub use content::ContentRejection;
pub use memory::{MemoryItem, MemoryView};
pub use merge::{Instruction, ItemState, LocalEntry, LocalView, Pending, PinState, merge};
pub use op::{OpAuthor, OpBody, OpKind, SignedOp};
pub use outbound::{ItemFacts, LocalChange, never_sync_at_creation, outbound};
pub use seq::{ReceiveCursor, SeqCheck};
pub use validate::{Delivery, MemberCheck, ReceiveContext, Rejection, VerifiedOp, validate};
pub use wire::{
    CatchUpBatch, CatchUpRequest, Chunk, DecodeError, Hello, Message, MessageTooLarge, Reassembler,
};
