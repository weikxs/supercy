//! The numbers sync is built on (design 03 and 07, section 7).

/// The protocol version this crate speaks.
pub const PROTOCOL_VERSION: u64 = 1;

/// The largest frame on the wire: 1 MiB. Larger messages travel as chunks.
pub const MAX_FRAME_BYTES: usize = 1024 * 1024;
/// The largest message put back together from chunks: 8 MiB (one image of at most
/// [`MAX_SYNC_IMAGE_BYTES`] and its envelope fit).
pub const MAX_MESSAGE_BYTES: usize = 8 * 1024 * 1024;
/// The deepest CBOR nesting a decoder accepts.
pub const MAX_DEPTH: usize = 16;
/// The most representations one item may carry.
pub const MAX_REPS: usize = 8;
/// The most file names a decoder reads (file references are refused anyway).
pub const MAX_FILE_NAMES: usize = 64;
/// The most operations in one catch-up batch.
pub const MAX_BATCH_OPS: usize = 256;
/// The most chunks one message is split into: a message of [`MAX_MESSAGE_BYTES`] needs nine,
/// since each chunk leaves room in its frame for the envelope.
pub const MAX_CHUNKS: usize = 9;

/// Item operations (push, use, pin, redirect) stamped further ahead of the receiver's wall clock
/// are refused: 10 minutes.
pub const MAX_ITEM_AHEAD_MS: u64 = 10 * 60 * 1000;
/// Delete and clear stamps further ahead of the receiver's wall clock are refused: 5 seconds.
pub const MAX_WATERMARK_AHEAD_MS: u64 = 5_000;

/// The largest image that is synced: 5 MiB (the receiver may keep less).
pub const MAX_SYNC_IMAGE_BYTES: usize = 5 * 1024 * 1024;
/// The longest side of a synced image, in pixels.
pub const MAX_IMAGE_SIDE: u32 = 16_384;

/// Deleted and cleared items stay restorable on the receiver this long: 7 days.
pub const SOFT_DELETE_MS: u64 = 7 * DAY_MS;
/// Tombstones are kept and sent in catch-up at least this long: 30 days.
pub const TOMBSTONE_RETENTION_MS: u64 = 30 * DAY_MS;
/// Catch-up reaches back this far for items: 24 hours.
pub const CATCH_UP_HORIZON_MS: u64 = DAY_MS;
/// Items a device sends one peer in catch-up per 24 hours.
pub const CATCH_UP_ITEMS_PER_DAY: u64 = 200;
/// The most pinned items a device keeps.
pub const MAX_PINNED: usize = 500;

/// One day in milliseconds.
pub const DAY_MS: u64 = 24 * 60 * 60 * 1000;

/// Pending facts (about ids not known here yet) kept for one peer's operations. A peer can name
/// any id, so what it may make this device store is bounded; facts past the bound are dropped.
pub const MAX_PENDING_PER_PEER: u64 = 2_000;
/// Pending facts kept for all peers together.
pub const MAX_PENDING: u64 = 10_000;
