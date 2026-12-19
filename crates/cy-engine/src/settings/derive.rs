//! What the engine derives from the settings: the capture filter's policy, the storage limits
//! and the list order.

use std::collections::BTreeSet;

use cy_filter::{FilterPolicy, PatternSet};
use cy_search::{ListOrder, PinPosition, SortOrder};
use cy_store::{Limits, MAX_ITEMS};

use super::{PinPositionSetting, Settings, SortSetting};

impl Settings {
    /// The capture filter's policy for these (validated) settings.
    #[must_use]
    pub fn filter_policy(&self) -> FilterPolicy {
        self.policy_with(PatternSet::new(&self.ignore_patterns).unwrap_or_default())
    }

    pub(super) fn policy_with(&self, ignore_patterns: PatternSet) -> FilterPolicy {
        let set = |list: &[String]| {
            list.iter()
                .map(|e| e.trim().to_owned())
                .collect::<BTreeSet<_>>()
        };
        FilterPolicy {
            ignored_apps: set(&self.ignored_apps),
            allowed_apps: self.allow_list_mode.then(|| set(&self.allowed_apps)),
            ignored_types: set(&self.ignored_types),
            ignore_patterns,
            record_text: self.record_text,
            record_images: self.record_images,
            record_files: self.record_files,
            max_text_bytes: usize::try_from(self.max_text_bytes).unwrap_or(usize::MAX),
            max_image_bytes: usize::try_from(self.max_image_bytes).unwrap_or(usize::MAX),
            detect_sensitive: self.detect_sensitive,
            sensitive_ttl_ms: self.sensitive_ttl_ms,
            keep_auto_generated: self.keep_auto_generated,
        }
    }

    /// The storage limits for these settings.
    #[must_use]
    pub fn limits(&self) -> Limits {
        Limits {
            max_items: usize::try_from(self.max_items).unwrap_or(MAX_ITEMS),
            max_image_total_bytes: self.max_image_total_bytes,
        }
    }

    /// The list order for these settings.
    #[must_use]
    pub fn list_order(&self) -> ListOrder {
        ListOrder {
            sort: match self.sort {
                SortSetting::LastUsed => SortOrder::LastUsed,
                SortSetting::FirstCopied => SortOrder::FirstCopied,
                SortSetting::CopyCount => SortOrder::CopyCount,
            },
            pins: match self.pin_position {
                PinPositionSetting::Top => PinPosition::Top,
                PinPositionSetting::Bottom => PinPosition::Bottom,
            },
        }
    }
}
