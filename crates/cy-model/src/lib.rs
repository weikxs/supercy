//! The Supercy history model: items, their representations, identifiers, clocks and fingerprints.
//!
//! Everything here is a plain value. There is no I/O and no clock; the only randomness is
//! [`ItemId::random`].

mod fingerprint;
mod hlc;
mod id;
mod item;
mod preview;
mod rep;
mod secret;
mod snapshot;

pub use fingerprint::{FINGERPRINT_LEN, Fingerprint, FingerprintKey, primary_rep};
pub use hlc::{DeviceTag, Hlc, HlcClock, MAX_HLC_COUNTER};
pub use id::{IdError, ItemId};
pub use item::{Item, SensitiveReason, Sensitivity, SourceApp};
pub use preview::{PREVIEW_CHARS, image_size, preview_text};
pub use rep::{ImageFormat, PNG_SIGNATURE, RepKind, Representation};
pub use secret::{SecretBytes, SecretString};
pub use snapshot::{ClipEntry, ClipboardSnapshot};
