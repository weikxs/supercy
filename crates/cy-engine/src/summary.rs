//! What lists and search results show about an item, kept in memory without the full content.

pub use cy_model::PREVIEW_CHARS;
use cy_model::{Hlc, Item, ItemId, RepKind, Sensitivity, SourceApp, image_size, preview_text};
use cy_store::ListEntry;

/// An item as lists show it. Holds a short preview, never the full content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemSummary {
    /// The item.
    pub id: ItemId,
    /// Kind of its primary representation.
    pub kind: RepKind,
    /// The first [`PREVIEW_CHARS`] characters of its text (file names for copied files); empty for
    /// images.
    pub preview: String,
    /// Whether it is pinned.
    pub pinned: bool,
    /// The letter key of a pinned item.
    pub pin_key: Option<char>,
    /// When it was pinned; pinned items are listed in this order.
    pub pinned_at: Option<Hlc>,
    /// Its last use.
    pub last_used: Hlc,
    /// When it was first copied (milliseconds since the Unix epoch).
    pub first_copied_ms: u64,
    /// How many times it was copied.
    pub copy_count: u32,
    /// The app it was copied from.
    pub source: Option<SourceApp>,
    /// Width and height of an image item, when known.
    pub image_size: Option<(u32, u32)>,
    /// Bytes of content.
    pub size_bytes: u64,
    /// When a sensitive item expires.
    pub sensitive_until_ms: Option<u64>,
    /// Whether text was cut to the limit.
    pub truncated: bool,
    /// Character ranges of `preview` that matched the search, for highlighting (search only).
    pub matches: Vec<(usize, usize)>,
}

impl ItemSummary {
    /// The summary of `item`.
    #[must_use]
    pub fn of(item: &Item) -> Self {
        Self {
            id: item.id,
            kind: item.kind(),
            preview: preview_text(&item.reps),
            pinned: item.pinned,
            pin_key: item.pin_key,
            pinned_at: item.pinned_at,
            last_used: item.last_used,
            first_copied_ms: item.first_copied_ms,
            copy_count: item.copy_count,
            source: item.source.clone(),
            image_size: image_size(&item.reps),
            size_bytes: item.size() as u64,
            sensitive_until_ms: match item.sensitivity {
                Sensitivity::Sensitive { expires_at_ms, .. } => Some(expires_at_ms),
                Sensitivity::Normal => None,
            },
            truncated: item.truncated,
            matches: Vec::new(),
        }
    }

    /// The summary of a stored list entry; equal to [`ItemSummary::of`] the stored item.
    #[must_use]
    pub(crate) fn of_entry(entry: ListEntry) -> Self {
        Self {
            id: entry.id,
            kind: entry.kind,
            preview: entry.preview,
            pinned: entry.pinned,
            pin_key: entry.pin_key,
            pinned_at: entry.pinned_at,
            last_used: entry.last_used,
            first_copied_ms: entry.first_copied_ms,
            copy_count: entry.copy_count,
            source: entry.source,
            image_size: entry.image_size,
            size_bytes: entry.size_bytes,
            sensitive_until_ms: entry.sensitive_until_ms,
            truncated: entry.truncated,
            matches: Vec::new(),
        }
    }

    /// Approximate heap memory held by this summary.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.preview.capacity()
            + self
                .source
                .as_ref()
                .map_or(0, |s| s.bundle_id.capacity() + s.name.capacity())
    }
}
