//! UniFFI bindings of the Supercy engine.
//!
//! The interface is coarse on purpose (design 04): the shell hands over clipboard snapshots and
//! user actions and gets back summaries and paste payloads. Item ids cross the boundary as
//! 32-digit hexadecimal strings. Without sync the engine never calls back on its own; the
//! callbacks are the [`Keystore`] the shell implements over the system keychain and, for sync
//! and pairing, the [`SyncObserver`] and [`PairingObserver`].
//!
//! Sync (design 03, 07): cy-ffi owns a small tokio runtime that exists only while sync or a
//! pairing runs; the engine stays single-threaded behind its mutex.
//!
//! The screenshot editor has its own object, [`AnnotationDocument`] (design 05).

uniffi::setup_scaffolding!();

mod annotation;
mod annotation_types;
mod convert;
mod devices;
mod engine;
mod error;
mod host;
mod images;
mod keystore;
mod networks;
mod observer;
mod pairing;
mod pairing_flow;
mod runtime;
mod settings;
mod snippets;
mod sync;
mod sync_types;
mod testing;
mod types;

pub use annotation::{
    AnnotationDocument, AnnotationError, AnnotationStyleConstants, annotation_file_name,
    annotation_style_constants, annotation_target_path,
};
pub use annotation_types::{
    AnnotationColor, AnnotationCommand, AnnotationPoint, AnnotationRect, AnnotationShape,
    AnnotationShapeKind, AnnotationStyle, ExportImageFormat, FileNameParts, RenderedRegion,
    ResizeHandle,
};
pub use engine::{
    PauseStatus, SupercyEngine, check_ignore_pattern, core_version, query_error, thumbnail_type,
};
pub use error::{KeystoreError, SupercyError};
pub use images::{
    CapturedImage, ImageOrigin, SavedAnnotation, annotation_source_id, max_saved_pins_bytes,
    max_screenshot_bytes, screenshot_source_id,
};
pub use keystore::Keystore;
pub use observer::{PairingObserver, SyncObserver};
#[doc(hidden)]
pub use runtime::MemoryNetwork;
pub use settings::{
    CaptureDefault, Language, MenuIcon, PinPosition, PopupPosition, Settings, SortOrder,
};
pub use snippets::{Snippet, SnippetGroup};
pub use sync_types::{
    DevicePlatform, HiddenItem, NetworkObservation, NetworkStatus, PairingCloseReason,
    PairingEvent, PairingInvite, PairingWindowInfo, PeerPauseReason, SyncDevice, SyncKeyProblem,
    SyncState, SyncStatus,
};
pub use types::{
    CapturePlan, ClipEntry, ClipboardSnapshot, DropReason, ImageFormat, IngestOutcome,
    IngestResult, ItemKind, ItemSummary, PasteRepresentation, PinsImport, SearchMode, SourceApp,
    TextRange,
};
