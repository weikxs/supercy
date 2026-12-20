//! Encrypted storage for the Supercy history.
//!
//! One SQLite database in WAL mode. Content, previews and source apps are sealed per item with
//! XChaCha20-Poly1305; the key is derived from a random data key kept in the system keystore.
//! Only counts, kinds, times, sizes and the pinned flag are stored in the clear (design 02).

mod annotation;
mod codec;
mod crypto;
mod error;
mod keys;
mod listing;
mod meta;
mod records;
mod rows;
mod schema;
mod side;
mod store;
mod sync;
mod sync_rows;
mod thumbs;

pub use error::StoreError;

/// Entry points for the fuzz targets; not part of the public interface.
#[cfg(feature = "fuzzing")]
#[doc(hidden)]
pub mod fuzzing {
    /// Decodes a stored body; returns whether it was valid.
    #[must_use]
    pub fn decode_body(bytes: &[u8]) -> bool {
        crate::codec::decode(bytes).is_ok()
    }
}
pub use annotation::MAX_ANNOTATION_BYTES;
pub use keys::DATA_KEY_ACCOUNT;
pub use listing::ListEntry;
pub use records::{Record, Space};
pub use schema::SCHEMA_VERSION;
pub use store::{DATABASE_FILE, Limits, LoadReport, MAX_ITEMS, MIN_ITEMS, Store};
pub use sync::{Enforce, Evicted, SyncWrite};
pub use sync_rows::{HiddenRow, SyncRow};
pub use thumbs::MAX_THUMBNAIL_BYTES;
