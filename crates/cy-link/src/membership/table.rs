//! Computing the member table from the event set: fixed points, not a replay in stamp order.
//!
//! [`analyse`] works in strata, each a function of the strata before it, so the result is a function of the
//! set alone:
//!
//! 1. **Authority** ([`admissions`]): every device a chain of joins reaches from the founder's self-join, with
//!    no cap. It decides which removals count, so learning more events can only make more removals count:
//!    remove-wins never depends on who is over the cap.
//! 2. **Removed**: the targets of the removals that count.
//! 3. **Live** ([`live`]): at most [`MAX_GROUP_MEMBERS`] devices, neither removed nor over the cap.
//! 4. **Needed** ([`needed`]): the devices whose events the table, or a removal that is kept, depends on.
//! 5. **Kept**: the events of needed devices that the table uses; everything else is dropped from the set.
//!
//! Dropping the events that are not kept leaves every stratum of the needed devices as it was (their joins,
//! the joins their removals name and the joins that admitted their authors are all kept), so the kept set
//! analyses to the same table and keeps itself: cleaning is idempotent, and a merge, the union of two sets
//! cleaned again, depends only on the union.

use std::collections::{BTreeMap, BTreeSet};

use super::merge::settle;
use super::{
    MAX_GROUP_MEMBERS, Member, MemberEvent, MemberKind, Membership, SortKey, event_hash, sort_key,
};
use crate::group::is_valid_device_name;
use crate::identity::DeviceId;

/// The member table of a group founded by `founder`, computed from its events as they are kept (a stored set
/// is kept already; anything else is cleaned first, as a merge would).
///
/// Stored events are trusted: every event enters a group either through [`super::merge_events`], which checks
/// it, or through [`super::sign_event`] on this device, and the layer above stores them where they cannot be changed
/// unnoticed.
#[must_use]
pub fn membership(founder: DeviceId, events: &[MemberEvent]) -> Membership {
    let mut ordered: Vec<(SortKey, &MemberEvent)> =
        events.iter().map(|e| (sort_key(e), e)).collect();
    ordered.sort_by(|a, b| a.0.cmp(&b.0));
    let (kept, analysis) = settle(founder, ordered.into_iter().map(|(_, e)| e).collect());
    table(founder, &kept, &analysis)
}

/// The table of a set that keeps itself, from its analysis.
fn table(founder: DeviceId, ordered: &[&MemberEvent], analysis: &Analysis) -> Membership {
    let vouched = vouches(founder, ordered, &analysis.admitted, &analysis.live);
    let mut state = Membership {
        founder,
        members: BTreeMap::new(),
        quarantined: BTreeMap::new(),
        removed: analysis.removed.clone(),
    };
    for (device, index) in &analysis.live {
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
    apply_names(&mut state, ordered, &analysis.admitted);
    state
}

/// What the strata say about a set in canonical order, and which of its events are kept.
pub(super) struct Analysis {
    /// Authority: each admitted device with the index of its earliest valid join.
    admitted: BTreeMap<DeviceId, usize>,
    /// Live devices (members and quarantined) with the index of the join that let them in.
    live: BTreeMap<DeviceId, usize>,
    /// The removed devices that are kept, each with the authors of the removals of it that are kept.
    removed: BTreeMap<DeviceId, BTreeSet<DeviceId>>,
    /// For each event, whether it is kept.
    pub(super) keep: Vec<bool>,
}

/// The analysis of `ordered`, which is in canonical order.
pub(super) fn analyse(founder: DeviceId, ordered: &[&MemberEvent]) -> Analysis {
    let admitted = admissions(founder, ordered);
    let joins = valid_joins(ordered, &admitted);
    let counting = counting_removals(ordered, &admitted, &joins);
    let targets: BTreeSet<DeviceId> = counting.keys().copied().collect();
    let live = live(founder, ordered, &admitted, &targets);
    let selected = kept_removals(ordered, &counting, &live);
    let strata = Strata {
        ordered,
        admitted: &admitted,
        joins: &joins,
        live: &live,
        removals: &selected,
    };
    let needed = needed(founder, &strata);
    let keep = kept(&strata, &needed);
    let tombstones = selected
        .iter()
        .filter(|(device, _)| needed.contains(*device))
        .map(|(device, indices)| {
            let by = indices.iter().map(|index| ordered[*index].author).collect();
            (*device, by)
        })
        .collect();
    Analysis {
        admitted,
        live,
        removed: tombstones,
        keep,
    }
}

/// The strata [`needed`] and [`kept`] work from.
struct Strata<'a, 'e> {
    ordered: &'a [&'e MemberEvent],
    admitted: &'a BTreeMap<DeviceId, usize>,
    /// The joins that count, by device and event hash, with their index.
    joins: &'a BTreeMap<(DeviceId, [u8; 32]), usize>,
    live: &'a BTreeMap<DeviceId, usize>,
    /// The removals that are kept, by target: the index of each.
    removals: &'a BTreeMap<DeviceId, Vec<usize>>,
}

impl Strata<'_, '_> {
    fn counts(&self, event: &MemberEvent) -> bool {
        acts_after_join(self.admitted, self.ordered, event)
    }

    /// The index of the join a kept removal names.
    fn named_join(&self, removal: usize) -> Option<usize> {
        match &self.ordered[removal].kind {
            MemberKind::Remove { device, join } => self.joins.get(&(*device, *join)).copied(),
            _ => None,
        }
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

/// The joins that count (by an admitted device, not stamped before its admission), by device and event hash,
/// with their index.
fn valid_joins(
    ordered: &[&MemberEvent],
    joined: &BTreeMap<DeviceId, usize>,
) -> BTreeMap<(DeviceId, [u8; 32]), usize> {
    ordered
        .iter()
        .enumerate()
        .filter(|(_, event)| acts_after_join(joined, ordered, event))
        .filter_map(|(index, event)| match &event.kind {
            MemberKind::Join { device, .. } => Some(((*device, event_hash(event)), index)),
            _ => None,
        })
        .collect()
}

/// Remove-wins: a removal by an admitted device counts whatever its stamp, when it names a join of its target
/// that counts. A device cut off by its own removal never learns later joins, so it cannot remove the devices
/// they admit. One removal per author and target: the first in canonical order. By target, in canonical order.
fn counting_removals(
    ordered: &[&MemberEvent],
    joined: &BTreeMap<DeviceId, usize>,
    joins: &BTreeMap<(DeviceId, [u8; 32]), usize>,
) -> BTreeMap<DeviceId, Vec<usize>> {
    let mut seen: BTreeSet<(DeviceId, DeviceId)> = BTreeSet::new();
    let mut removals: BTreeMap<DeviceId, Vec<usize>> = BTreeMap::new();
    for (index, event) in ordered.iter().enumerate() {
        if let MemberKind::Remove { device, join } = &event.kind
            && acts_after_join(joined, ordered, event)
            && joins.contains_key(&(*device, *join))
            && seen.insert((event.author, *device))
        {
            removals.entry(*device).or_default().push(index);
        }
    }
    removals
}

/// The live devices, at most [`MAX_GROUP_MEMBERS`]: the founder unless it was removed, then, in rounds and in
/// canonical order within a round, each device that is not removed, with a join that counts by a live or
/// removed device, while there is room. Each with the index of the join that let it in.
fn live(
    founder: DeviceId,
    ordered: &[&MemberEvent],
    admitted: &BTreeMap<DeviceId, usize>,
    removed: &BTreeSet<DeviceId>,
) -> BTreeMap<DeviceId, usize> {
    let mut live = BTreeMap::new();
    if let Some(genesis) = admitted.get(&founder)
        && !removed.contains(&founder)
    {
        live.insert(founder, *genesis);
    }
    loop {
        let mut changed = false;
        for (index, event) in ordered.iter().enumerate() {
            if live.len() >= MAX_GROUP_MEMBERS {
                return live;
            }
            let MemberKind::Join { device, .. } = &event.kind else {
                continue;
            };
            let author_may = live.contains_key(&event.author) || removed.contains(&event.author);
            if live.contains_key(device)
                || removed.contains(device)
                || !author_may
                || !acts_after_join(admitted, ordered, event)
            {
                continue;
            }
            live.insert(*device, index);
            changed = true;
        }
        if !changed {
            return live;
        }
    }
}

/// Of the removals that count, the ones kept: for each target, those by live devices, and the first in
/// canonical order of those by other devices (one is enough for remove-wins; more only add bytes).
fn kept_removals(
    ordered: &[&MemberEvent],
    counting: &BTreeMap<DeviceId, Vec<usize>>,
    live: &BTreeMap<DeviceId, usize>,
) -> BTreeMap<DeviceId, Vec<usize>> {
    counting
        .iter()
        .map(|(device, indices)| {
            let mut other_kept = false;
            let kept = indices
                .iter()
                .copied()
                .filter(|index| {
                    let by_live = live.contains_key(&ordered[*index].author);
                    let first_other = !by_live && !other_kept;
                    other_kept |= first_other;
                    by_live || first_other
                })
                .collect();
            (*device, kept)
        })
        .collect()
}

/// The devices the table and the kept removals depend on: the founder, the live devices, and the removed
/// devices a live device admitted or removed; then, until nothing changes, the author of the admission (and of
/// the live admission) of each, and for a removed one the authors of its kept removals and of the joins they
/// name.
///
/// A removed device outside this set was admitted and removed only by devices that are removed themselves or
/// gone (a device that a member made and removed again, and that member was removed later), and is needed by
/// no removal that is kept: its tombstone and its own removals are dropped. Its removals only removed devices
/// that are dropped as well, so remove-wins holds for every device that is kept. A removal a live device signed
/// keeps its tombstone, so a device that was away and still holds the removed device's join cannot bring it
/// back.
fn needed(founder: DeviceId, strata: &Strata<'_, '_>) -> BTreeSet<DeviceId> {
    let ordered = strata.ordered;
    let mut needed: BTreeSet<DeviceId> = strata.live.keys().copied().collect();
    if strata.admitted.contains_key(&founder) {
        needed.insert(founder);
    }
    for ((device, _), index) in strata.joins {
        if strata.removals.contains_key(device) && strata.live.contains_key(&ordered[*index].author)
        {
            needed.insert(*device);
        }
    }
    for (device, removals) in strata.removals {
        if removals
            .iter()
            .any(|removal| strata.live.contains_key(&ordered[*removal].author))
        {
            needed.insert(*device);
        }
    }
    let mut pending: Vec<DeviceId> = needed.iter().copied().collect();
    while let Some(device) = pending.pop() {
        let mut depends_on: Vec<DeviceId> = Vec::new();
        for index in [strata.admitted.get(&device), strata.live.get(&device)]
            .into_iter()
            .flatten()
        {
            depends_on.push(ordered[*index].author);
        }
        for removal in strata.removals.get(&device).into_iter().flatten() {
            depends_on.push(ordered[*removal].author);
            if let Some(join) = strata.named_join(*removal) {
                depends_on.push(ordered[join].author);
            }
        }
        for author in depends_on {
            if needed.insert(author) {
                pending.push(author);
            }
        }
    }
    needed
}

/// For each event, whether it is kept: it counts, its author is needed, and the table or a kept removal uses
/// it. A join of a needed device is kept when it is the device's admission or live admission, when a kept
/// removal names it, or when a live device signed it (a vouch); a removal when it is kept and its target is
/// needed; confirmations, names and newer kinds only from live devices (confirmations only of live ones).
fn kept(strata: &Strata<'_, '_>, needed: &BTreeSet<DeviceId>) -> Vec<bool> {
    let named: BTreeSet<usize> = strata
        .removals
        .values()
        .flatten()
        .filter_map(|removal| strata.named_join(*removal))
        .collect();
    let kept_removals: BTreeSet<usize> = strata.removals.values().flatten().copied().collect();
    let live = strata.live;
    strata
        .ordered
        .iter()
        .enumerate()
        .map(|(index, event)| {
            let by_live = live.contains_key(&event.author);
            needed.contains(&event.author)
                && strata.counts(event)
                && match &event.kind {
                    MemberKind::Join { device, .. } => {
                        needed.contains(device)
                            && (strata.admitted.get(device) == Some(&index)
                                || live.get(device) == Some(&index)
                                || named.contains(&index)
                                || by_live)
                    }
                    MemberKind::Remove { device, .. } => {
                        kept_removals.contains(&index) && needed.contains(device)
                    }
                    MemberKind::Confirm { device } => by_live && live.contains_key(device),
                    MemberKind::Rename { .. } | MemberKind::Other { .. } => by_live,
                }
        })
        .collect()
}

/// The current members, each with the member that vouched for it: the least fixed point from the founder
/// through joins and confirmations signed by current members, among the live devices.
fn vouches(
    founder: DeviceId,
    ordered: &[&MemberEvent],
    joined: &BTreeMap<DeviceId, usize>,
    live: &BTreeMap<DeviceId, usize>,
) -> BTreeMap<DeviceId, Option<DeviceId>> {
    let mut vouched = BTreeMap::new();
    if !live.contains_key(&founder) {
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
                && live.contains_key(&device)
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
