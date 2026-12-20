//! Engine errors. Messages never contain clipboard content.

use cy_store::StoreError;

use crate::SettingsError;

/// What went wrong in the engine.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    /// Storage failed; see the inner error for what to do.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// A setting is out of range.
    #[error(transparent)]
    Setting(#[from] SettingsError),
    /// No item has this id.
    #[error("the item no longer exists")]
    NotFound,
    /// Only pinned items have letter keys.
    #[error("only pinned items have a letter key; pin the item first")]
    NotPinned,
    /// Letter keys are `a` to `z`.
    #[error("a pin key is a letter from a to z")]
    InvalidPinKey,
    /// Another pinned item has this letter.
    #[error("another pinned item already uses this letter; choose another one")]
    PinKeyTaken,
    /// A snippet or group name is empty or too long, or a snippet text is empty or too long.
    #[error("a snippet needs a text, and names and texts have a length limit")]
    InvalidSnippet,
    /// There are already as many snippets or groups as Supercy keeps.
    #[error("there are already as many snippets or groups as Supercy keeps; delete some first")]
    SnippetLimit,
    /// More data than Supercy keeps for this.
    #[error("this is more than Supercy keeps; make it smaller")]
    TooLarge,
    /// A file to import is not a Supercy pins file this version reads, or is damaged.
    #[error("this is not a Supercy pins file, or it is damaged or from a newer Supercy")]
    InvalidPinsFile,
    /// A file could not be read or written.
    #[error("the file could not be read or written ({0})")]
    File(std::io::ErrorKind),
    /// An internal consistency check failed (a bug, never user data).
    #[error("an internal check failed; please report this")]
    Internal,
    /// Sync is not set up on this device.
    #[error("sync is not set up on this device; pair it with another device first")]
    SyncNotSetUp,
    /// The identity or group does not belong together, or this device is not a current member.
    #[error("this device is not a member of that sync group")]
    NotAGroupMember,
    /// The system random number generator failed.
    #[error("the system random number generator failed")]
    Random,
}
