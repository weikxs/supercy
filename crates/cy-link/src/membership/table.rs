//! Computing the member table from the event set: fixed points, not a replay in stamp order.

use std::collections::{BTreeMap, BTreeSet};

use cy_model::Hlc;

use super::{Member, MemberEvent, MemberKind, Membership, SortKey, event_hash, sort_key};
use crate::group::is_valid_device_name;
use crate::identity::DeviceId;

/// The member table of a group founded by `founder`, computed from its events.
///
/// Stored events are trusted: every event enters a group either through [`super::merge_events`], which checks
/// it, or through [`super::sign_event`] on this device, and the layer above stores them where they cannot be changed
/// unnoticed.
#[must_use]
pub fn membership(founder: DeviceId, events: &[MemberEvent]) -> Membership {
    let mut ordered: Vec<(SortKey, &MemberEvent)> =
        events.iter().map(|e| (sort_key(e), e)).collect();
    ordered.sort_by(|a, b| a.0.cmp(&b.0));
    let ordered: Vec<&MemberEvent> = ordered.into_iter().map(|(_, e)| e).collect();
    let joined = admissions(founder, &ordered);
    let removed = removals(&ordered, &joined);
    let vouched = vouches(founder, &ordered, &joined, &removed);
    let mut state = Membership {
        founder,
        members: BTreeMap::new(),
        quarantined: BTreeMap::new(),
        removed,
    };
    for (device, index) in &joined {
        if state.removed.contains_key(device) {
            continue;
        }
        let Some(member) = member_from(ordered[*index]) else {
            continue;
        };
        match vouched.get(device) {
            Some(by) => {
                let member = Member {
                    vouched_by: *by,
                    ..member
                };
                state.members.insert(*device, member);
            }
            None => {
                state.quarantined.insert(*device, member);
            }
        }
    }
    apply_names(&mut state, &ordered, &joined);
    state
}

/// What decides whether an event of a set counts, for bounding the set before it is stored.
pub(super) struct Counting {
    /// Each admitted device with the stamp of its admission.
    admitted_at: BTreeMap<DeviceId, Hlc>,
    /// The joins that count, by device and event hash.
    valid_joins: BTreeSet<(DeviceId, [u8; 32])>,
}

impl Counting {
    /// Whether the author of `event` was admitted, and `event` is not stamped before that.
    pub(super) fn counts(&self, event: &MemberEvent) -> bool {
        self.admitted_at
            .get(&event.author)
            .is_some_and(|stamp| event.stamp >= *stamp)
    }

    /// Whether `join` is the hash of a join of `device` that counts.
    pub(super) fn is_valid_join(&self, device: DeviceId, join: [u8; 32]) -> bool {
        self.valid_joins.contains(&(device, join))
    }
}

/// [`Counting`] for `ordered`, which is in canonical order.
pub(super) fn counting(founder: DeviceId, ordered: &[&MemberEvent]) -> Counting {
    let joined = admissions(founder, ordered);
    Counting {
        admitted_at: joined
            .iter()
            .map(|(device, index)| (*device, ordered[*index].stamp))
            .collect(),
        valid_joins: valid_joins(ordered, &joined),
    }
}

/// Each admitted device with the index of its earliest valid join: the least fixed point from the founder's
/// self-join, where a join counts when its author is admitted and it is not stamped before that admission.
fn admissions(founder: DeviceId, ordered: &[&MemberEvent]) -> BTreeMap<DeviceId, usize> {
    let mut joined = BTreeMap::new();
    let genesis = ordered.iter().position(|e| {
        e.author == founder
            && matches!(&e.kind, MemberKind::Join { device, .. } if *device == founder)
    });
    let Some(genesis) = genesis else {
        return joined;
    };
    joined.insert(founder, genesis);
    loop {
        let mut changed = false;
        for (index, event) in ordered.iter().enumerate() {
            let MemberKind::Join { device, .. } = &event.kind else {
                continue;
            };
            if *device == founder || !acts_after_join(&joined, ordered, event) {
                continue;
            }
            if joined.get(device).is_none_or(|current| index < *current) {
                joined.insert(*device, index);
                changed = true;
            }
        }
        if !changed {
            return joined;
        }
    }
}

/// Whether the author of `event` was admitted, and `event` is not stamped before that.
fn acts_after_join(
    joined: &BTreeMap<DeviceId, usize>,
    ordered: &[&MemberEvent],
    event: &MemberEvent,
) -> bool {
    joined
        .get(&event.author)
        .is_some_and(|index| event.stamp >= ordered[*index].stamp)
}

/// Remove-wins: a removal by an admitted device counts whatever its stamp, when it names a join of its target
/// that counts. A device cut off by its own removal never learns later joins, so it cannot remove the devices
/// they admit.
fn removals(
    ordered: &[&MemberEvent],
    joined: &BTreeMap<DeviceId, usize>,
) -> BTreeMap<DeviceId, BTreeSet<DeviceId>> {
    let valid_joins = valid_joins(ordered, joined);
    let mut removed: BTreeMap<DeviceId, BTreeSet<DeviceId>> = BTreeMap::new();
    for event in ordered {
        if let MemberKind::Remove { device, join } = &event.kind
            && acts_after_join(joined, ordered, event)
            && valid_joins.contains(&(*device, *join))
        {
            removed.entry(*device).or_default().insert(event.author);
        }
    }
    removed
}

/// The joins that count: by an admitted device, not stamped before its admission.
fn valid_joins(
    ordered: &[&MemberEvent],
    joined: &BTreeMap<DeviceId, usize>,
) -> BTreeSet<(DeviceId, [u8; 32])> {
    ordered
        .iter()
        .filter(|event| acts_after_join(joined, ordered, event))
        .filter_map(|event| match &event.kind {
            MemberKind::Join { device, .. } => Some((*device, event_hash(event))),
            _ => None,
        })
        .collect()
}

/// The current members, each with the member that vouched for it: the least fixed point from the founder
/// through joins and confirmations signed by current members.
fn vouches(
    founder: DeviceId,
    ordered: &[&MemberEvent],
    joined: &BTreeMap<DeviceId, usize>,
    removed: &BTreeMap<DeviceId, BTreeSet<DeviceId>>,
) -> BTreeMap<DeviceId, Option<DeviceId>> {
    let mut vouched = BTreeMap::new();
    if !joined.contains_key(&founder) || removed.contains_key(&founder) {
        return vouched;
    }
    vouched.insert(founder, None);
    loop {
        let mut changed = false;
        for event in ordered {
            let device = match &event.kind {
                MemberKind::Join { device, .. } | MemberKind::Confirm { device } => *device,
                _ => continue,
            };
            let counts = !vouched.contains_key(&device)
                && joined.contains_key(&device)
                && !removed.contains_key(&device)
                && vouched.contains_key(&event.author)
                && acts_after_join(joined, ordered, event);
            if counts {
                vouched.insert(device, Some(event.author));
                changed = true;
            }
        }
        if !changed {
            return vouched;
        }
    }
}

fn member_from(join: &MemberEvent) -> Option<Member> {
    let MemberKind::Join {
        device,
        dx_public,
        platform,
        ..
    } = &join.kind
    else {
        return None;
    };
    Some(Member {
        device: *device,
        dx_public: *dx_public,
        platform: *platform,
        name: None,
        added_by: join.author,
        join: event_hash(join),
        vouched_by: None,
        joined_at: join.stamp,
    })
}

/// Each device's latest valid rename of itself; a name that breaks the naming rules is ignored.
fn apply_names(
    state: &mut Membership,
    ordered: &[&MemberEvent],
    joined: &BTreeMap<DeviceId, usize>,
) {
    for event in ordered {
        let MemberKind::Rename { device, name } = &event.kind else {
            continue;
        };
        if *device != event.author
            || !is_valid_device_name(name)
            || !acts_after_join(joined, ordered, event)
        {
            continue;
        }
        let entry = state
            .members
            .get_mut(device)
            .or_else(|| state.quarantined.get_mut(device));
        if let Some(member) = entry {
            member.name = Some(name.clone());
        }
    }
}
