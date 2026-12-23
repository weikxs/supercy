//! Merging received events into ours, and the bounds on the merged set.
//!
//! Every device must be able to store, reload, send and pair with its event set, and a removal must always
//! still fit, however a member misbehaves. So a set keeps only the events the member table needs (see the
//! `table` module: events of live devices that count, and the tombstones remove-wins needs; well formed), at
//! most [`super::MAX_GROUP_MEMBERS`] live devices, at most [`MAX_EVENTS_PER_AUTHOR`] of each author's joins,
//! confirmations and newer kinds, one removal per author and target, and each device's latest rename of
//! itself. A merge whose result would still be larger than the limits is refused, and removals have room of
//! their own ([`REMOVE_RESERVE_EVENTS`], [`REMOVE_RESERVE_BYTES`]) that other kinds cannot fill.

use std::collections::BTreeMap;

use super::codec::{encode_kind, event_to_value};
use super::table::{Analysis, analyse};
use super::{MAX_CLOCK_AHEAD_MS, MemberEvent, MemberKind, SortKey, sort_key, verify_event};
use crate::group::{GroupId, is_valid_device_name};
use crate::identity::DeviceId;

/// The most events a group may hold.
pub const MAX_EVENTS: usize = 4096;
/// The most bytes a group's events may take, as CBOR: a stored group, a pairing message and a session record
/// all have room for them.
pub const MAX_EVENT_BYTES: usize = 896 * 1024;
/// Of [`MAX_EVENTS`], the events only removals may use.
pub const REMOVE_RESERVE_EVENTS: usize = 512;
/// Of [`MAX_EVENT_BYTES`], the bytes only removals may use.
pub const REMOVE_RESERVE_BYTES: usize = 128 * 1024;
/// The most joins, confirmations and newer kinds one author may sign.
pub const MAX_EVENTS_PER_AUTHOR: usize = 256;
/// The most events of newer kinds one author may sign.
pub const MAX_OTHER_PER_AUTHOR: usize = 16;
/// The largest event of a newer kind, as CBOR of its kind.
pub const MAX_OTHER_BYTES: usize = 1024;

/// A merge or a new event was refused: the group would hold more events than allowed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the group would hold more membership events than allowed")]
pub struct TooManyEvents;

/// The union of our events and theirs, bounded, in canonical order. Ours were checked when they were stored;
/// each of theirs that is new here is checked now, and dropped when its signature or certificate is invalid
/// or it is stamped more than [`MAX_CLOCK_AHEAD_MS`] after `now_ms` (this device's wall clock). The union is
/// then bounded (see the module documentation); it depends only on the union, not on which side brought what.
///
/// # Errors
///
/// Returns [`TooManyEvents`] when the bounded union is still over a limit that ours was not over; nothing is
/// merged then.
pub fn merge_events(
    group_id: &GroupId,
    founder: DeviceId,
    ours: &[MemberEvent],
    theirs: &[MemberEvent],
    now_ms: u64,
) -> Result<Vec<MemberEvent>, TooManyEvents> {
    let mut merged: BTreeMap<SortKey, &MemberEvent> =
        ours.iter().map(|e| (sort_key(e), e)).collect();
    let limit = now_ms.saturating_add(MAX_CLOCK_AHEAD_MS);
    for event in theirs {
        let key = sort_key(event);
        if merged.contains_key(&key) {
            continue;
        }
        if event.stamp.wall_ms() > limit {
            tracing::warn!("dropped a membership event stamped too far in the future");
            continue;
        }
        if !verify_event(group_id, event) {
            tracing::warn!("dropped a membership event with an invalid signature");
            continue;
        }
        merged.insert(key, event);
    }
    let kept = bounded(founder, merged.into_values().collect());
    check_growth(ours, &kept)?;
    Ok(kept)
}

/// Our events with `event`, signed on this device, added and bounded.
///
/// # Errors
///
/// Returns [`TooManyEvents`] when the event does not fit: its author signed the most events allowed, or the
/// set would be over a limit.
pub(crate) fn appended(
    founder: DeviceId,
    ours: &[MemberEvent],
    event: &MemberEvent,
) -> Result<Vec<MemberEvent>, TooManyEvents> {
    let key = sort_key(event);
    let mut all: Vec<&MemberEvent> = ours.iter().chain(std::iter::once(event)).collect();
    all.sort_by_cached_key(|e| sort_key(e));
    let kept = bounded(founder, all);
    if !kept.iter().any(|e| sort_key(e) == key) {
        return Err(TooManyEvents);
    }
    check_growth(ours, &kept)?;
    Ok(kept)
}

/// The events of `ordered` (in canonical order) that are kept.
fn bounded(founder: DeviceId, ordered: Vec<&MemberEvent>) -> Vec<MemberEvent> {
    settle(founder, ordered).0.into_iter().cloned().collect()
}

/// The events of `ordered` (in canonical order) that are kept, with their analysis: well formed, each
/// device's latest rename of itself, and then, until nothing changes, those the table keeps within the
/// per-author limits. Dropping an event can change what the table keeps (a join over its author's limit, for
/// example), hence the repetition; it ends because every round only drops events.
pub(super) fn settle(
    founder: DeviceId,
    ordered: Vec<&MemberEvent>,
) -> (Vec<&MemberEvent>, Analysis) {
    let mut kept = latest_names(ordered.into_iter().filter(|e| is_well_formed(e)).collect());
    loop {
        let analysis = analyse(founder, &kept);
        let next = within_limits(
            kept.iter()
                .zip(&analysis.keep)
                .filter(|(_, wanted)| **wanted)
                .map(|(event, _)| *event),
        );
        if next.len() == kept.len() {
            return (next, analysis);
        }
        kept = next;
    }
}

/// A rename names its author with a valid name, and a newer kind is not too large.
fn is_well_formed(event: &MemberEvent) -> bool {
    match &event.kind {
        MemberKind::Rename { device, name } => {
            *device == event.author && is_valid_device_name(name)
        }
        MemberKind::Other { .. } => encode_kind(&event.kind).len() <= MAX_OTHER_BYTES,
        _ => true,
    }
}

/// Without renames superseded by a later rename of the same device: only the latest one ever counts.
fn latest_names(ordered: Vec<&MemberEvent>) -> Vec<&MemberEvent> {
    let latest: BTreeMap<DeviceId, usize> = ordered
        .iter()
        .enumerate()
        .filter(|(_, e)| matches!(e.kind, MemberKind::Rename { .. }))
        .map(|(index, e)| (e.author, index))
        .collect();
    ordered
        .into_iter()
        .enumerate()
        .filter(|(index, e)| {
            !matches!(e.kind, MemberKind::Rename { .. }) || latest.get(&e.author) == Some(index)
        })
        .map(|(_, e)| e)
        .collect()
}

/// Of the kept events, in canonical order, at most [`MAX_EVENTS_PER_AUTHOR`] joins, confirmations and newer
/// kinds per author (of those at most [`MAX_OTHER_PER_AUTHOR`] newer kinds).
fn within_limits<'a>(kept: impl Iterator<Item = &'a MemberEvent>) -> Vec<&'a MemberEvent> {
    let mut signed: BTreeMap<DeviceId, (usize, usize)> = BTreeMap::new();
    kept.filter(|event| {
        let (all, other) = signed.entry(event.author).or_default();
        match &event.kind {
            MemberKind::Remove { .. } | MemberKind::Rename { .. } => true,
            MemberKind::Other { .. } => {
                let fits = *all < MAX_EVENTS_PER_AUTHOR && *other < MAX_OTHER_PER_AUTHOR;
                if fits {
                    *all += 1;
                    *other += 1;
                }
                fits
            }
            MemberKind::Join { .. } | MemberKind::Confirm { .. } => {
                let fits = *all < MAX_EVENTS_PER_AUTHOR;
                if fits {
                    *all += 1;
                }
                fits
            }
        }
    })
    .collect()
}

/// How many events, and how many bytes, in all and without removals (`kept_*`).
#[derive(Default)]
struct Size {
    events: usize,
    bytes: usize,
    kept_events: usize,
    kept_bytes: usize,
}

impl Size {
    fn of(events: &[MemberEvent]) -> Self {
        events.iter().fold(Self::default(), |size, event| {
            let bytes = event_bytes(event);
            let removal = matches!(event.kind, MemberKind::Remove { .. });
            Self {
                events: size.events + 1,
                bytes: size.bytes + bytes,
                kept_events: size.kept_events + usize::from(!removal),
                kept_bytes: size.kept_bytes + if removal { 0 } else { bytes },
            }
        })
    }
}

/// The size of an event as stored and sent.
fn event_bytes(event: &MemberEvent) -> usize {
    let mut bytes = Vec::new();
    // Serializing an in-memory value into a Vec cannot fail.
    let _ = ciborium::ser::into_writer(&event_to_value(event), &mut bytes);
    bytes.len()
}

/// Refuses `after` when it is over a limit, and further over it than `before`: a set stored by an earlier
/// version may already be over, and must still take a removal.
fn check_growth(before: &[MemberEvent], after: &[MemberEvent]) -> Result<(), TooManyEvents> {
    let (before, after) = (Size::of(before), Size::of(after));
    let grows_over = |after: usize, before: usize, max: usize| after > max && after > before;
    let over = grows_over(after.events, before.events, MAX_EVENTS)
        || grows_over(after.bytes, before.bytes, MAX_EVENT_BYTES)
        || grows_over(
            after.kept_events,
            before.kept_events,
            MAX_EVENTS - REMOVE_RESERVE_EVENTS,
        )
        || grows_over(
            after.kept_bytes,
            before.kept_bytes,
            MAX_EVENT_BYTES - REMOVE_RESERVE_BYTES,
        );
    if over {
        tracing::warn!("refused membership events over the group's limits");
        return Err(TooManyEvents);
    }
    Ok(())
}
