//! Removing many entries at once leaves the same index as removing them one by one.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers fail loudly, like the tests themselves"
)]

use std::borrow::Cow;

use cy_model::{DeviceTag, Hlc, ItemId, RepKind};
use cy_search::{IndexDoc, ListOrder, SearchIndex};

fn id(n: u8) -> ItemId {
    ItemId::from_bytes([n; 16])
}

fn index(count: u8) -> SearchIndex {
    let mut index = SearchIndex::new();
    for n in 0..count {
        index.push(&IndexDoc {
            id: id(n),
            kind: RepKind::Text,
            pinned: false,
            pinned_at: None,
            last_used: Hlc::new(u64::from(n), 0, DeviceTag::default()),
            first_copied_ms: u64::from(n),
            copy_count: 1,
            text: Cow::Owned(format!("item {n}")),
        });
    }
    index
}

fn listed(index: &SearchIndex) -> Vec<ItemId> {
    index.list(None, ListOrder::default(), 0, 1_000)
}

#[test]
fn removing_many_matches_removing_one_by_one() {
    let gone: Vec<ItemId> = (0..50).filter(|n| n % 3 != 1).map(id).collect();
    let mut one_by_one = index(50);
    for removed in &gone {
        assert!(one_by_one.remove(*removed));
    }
    let mut at_once = index(50);

    assert_eq!(at_once.remove_many(&gone), gone.len());

    assert_eq!(listed(&at_once), listed(&one_by_one));
    assert_eq!(at_once.len(), 50 - gone.len());
}

#[test]
fn removing_unknown_or_no_ids_changes_nothing() {
    let mut index = index(5);

    assert_eq!(index.remove_many(&[]), 0);
    assert_eq!(index.remove_many(&[id(9), id(9)]), 0);
    assert_eq!(listed(&index).len(), 5);
    assert_eq!(index.remove_many(&[id(2), id(2)]), 1);

    assert_eq!(listed(&index).len(), 4);
    assert!(!listed(&index).contains(&id(2)));
}
