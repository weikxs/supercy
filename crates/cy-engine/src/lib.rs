//! The Supercy core service.
//!
//! [`Engine`] composes the model, the capture filter, the search index and the encrypted store:
//! a platform shell hands it clipboard snapshots and user actions, and asks it for lists,
//! search results and paste payloads. The engine never starts threads or timers: time-based work
//! (expiring sensitive items) runs when the shell calls [`Engine::tick`], at the moment the
//! engine said it would be due.

mod engine;
mod error;
mod ingest;
mod loaded;
mod pause;
mod persist;
mod pins;
mod query;
mod saved_annotation;
mod screen_pins;
mod screenshot;
mod settings;
mod snippets;
mod summary;
mod sync;
mod thumbnails;
mod transfer;

pub use cy_filter::DropReason;
pub use cy_search::MatchMode;
pub use cy_search::{PinPosition, SortOrder};
pub use engine::Engine;
pub use error::EngineError;
pub use ingest::{CapturePlan, IngestOutcome, IngestReport};
pub use pause::PauseState;
pub use saved_annotation::SavedAnnotation;
pub use screen_pins::MAX_SAVED_PINS_BYTES;
pub use screenshot::{
    ANNOTATION_SOURCE_ID, ImageOrigin, MAX_SCREENSHOT_BYTES, OwnImage, SCREENSHOT_SOURCE_ID,
};
pub use settings::{
    CaptureDefault, DEFAULT_IGNORED_APPS, DEFAULT_TITLE_LENGTH, Language, MenuIcon,
    PinPositionSetting, PopupPosition, SearchModeSetting, Settings, SettingsError, SortSetting,
    check_pattern,
};
pub use snippets::{
    MAX_SNIPPET_CHARS, MAX_SNIPPET_GROUPS, MAX_SNIPPET_NAME_CHARS, MAX_SNIPPETS, Snippet,
    SnippetGroup,
};
pub use summary::{ItemSummary, PREVIEW_CHARS};
pub use sync::{
    Frames, HiddenItem, RECENTLY_HIDDEN_LIMIT, SYNC_IDENTITY_ACCOUNT, SyncFault, SyncReport,
};
pub use thumbnails::THUMBNAIL_TYPE;
pub use transfer::{MAX_PINS_FILE_BYTES, PINS_FORMAT, PINS_VERSION, PinsImport};
