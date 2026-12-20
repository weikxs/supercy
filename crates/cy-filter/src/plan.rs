//! What a shell reads for a clipboard change, decided from the type names alone: whether the
//! copy is dropped whatever its data, and otherwise which entries' data the filter uses. Built
//! from the same tables and rules as [`crate::decide`], so a shell never keeps its own copy.

use cy_model::SourceApp;

use crate::capture::{Slot, slot_of, used_slots};
use crate::markers::{TypeMarker, find_named_marker, type_marker};
use crate::{DropReason, FilterPolicy, rules_before_content};

/// The macOS shell hands an item's TIFF on as a PNG (an uncompressed TIFF is many times larger)
/// when the item has no PNG and the conversion works, so the filter may see either name.
const REENCODED_FROM: &str = "public.tiff";
/// The type a re-encoded TIFF arrives as.
const REENCODED_TO: &str = "public.png";

/// What the filter does with a clipboard change, from its type names (one list per item).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapturePlan {
    /// Set when [`crate::decide`] drops the change before reading its content, whatever the
    /// data: the reason it gives (a marker read from its data can only turn it into
    /// [`DropReason::Concealed`]).
    pub drop_without_data: Option<DropReason>,
    /// For each type of each item, whether the filter uses its data. When the change is dropped
    /// before its content, only the markers whose meaning is in their data.
    pub wanted: Vec<Vec<bool>>,
}

/// Plans the reading of a change with these type names, copied from `front_app`, under
/// `policy`.
#[must_use]
pub fn capture_plan(
    items: &[Vec<String>],
    front_app: Option<&SourceApp>,
    policy: &FilterPolicy,
) -> CapturePlan {
    let marker = find_named_marker(items.iter().flatten().map(String::as_str));
    let certain = items
        .iter()
        .flat_map(|types| certain_types(types))
        .map(String::as_str);
    match rules_before_content(marker, certain, front_app, policy) {
        Some(reason) => CapturePlan {
            drop_without_data: Some(reason),
            wanted: data_markers(items),
        },
        None => CapturePlan {
            drop_without_data: None,
            wanted: used_entries(items),
        },
    }
}

/// For each type of each item, whether it is a marker whose meaning is in its data: all that is
/// read of a change dropped before its content.
#[must_use]
pub fn data_markers(items: &[Vec<String>]) -> Vec<Vec<bool>> {
    items
        .iter()
        .map(|types| types.iter().map(|t| reads_data(t)).collect())
        .collect()
}

fn reads_data(type_id: &str) -> bool {
    type_marker(type_id) == Some(TypeMarker::InData)
}

/// The types of an item the filter certainly sees: all but a TIFF the shell may re-encode.
fn certain_types(types: &[String]) -> impl Iterator<Item = &String> {
    let reencoded =
        types.iter().any(|t| t == REENCODED_FROM) && !types.iter().any(|t| t == REENCODED_TO);
    types
        .iter()
        .filter(move |t| !(reencoded && *t == REENCODED_FROM))
}

/// The entries ingest reads (see [`used_slots`]) and the markers read from their data. Every
/// image type of the item holding the image read is wanted: the shell may re-encode one into
/// another within an item.
fn used_entries(items: &[Vec<String>]) -> Vec<Vec<bool>> {
    let used = used_slots(items.iter().flatten().map(String::as_str));
    let mut slots = used.into_iter();
    let per_item: Vec<Vec<Option<Slot>>> = items
        .iter()
        .map(|types| slots.by_ref().take(types.len()).collect())
        .collect();
    let image_item = per_item.iter().position(|slots| {
        slots
            .iter()
            .any(|slot| matches!(slot, Some(Slot::Image(_))))
    });
    items
        .iter()
        .zip(per_item)
        .enumerate()
        .map(|(index, (types, slots))| {
            types
                .iter()
                .zip(slots)
                .map(|(type_id, slot)| {
                    let other_image = image_item == Some(index) && is_image(type_id);
                    slot.is_some() || other_image || reads_data(type_id)
                })
                .collect()
        })
        .collect()
}

fn is_image(type_id: &str) -> bool {
    matches!(slot_of(type_id), Some(Slot::Image(_)))
}
