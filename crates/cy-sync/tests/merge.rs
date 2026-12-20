//! The merge rules, case by case, and their algebra: any order, grouping or repetition of the
//! same operations ends in the same history.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "tests fail loudly"
)]

mod common;

use std::collections::BTreeMap;

use common::{NOW_MS, device, id, key, text};
use cy_link::DeviceId;
use cy_model::{DeviceTag, Hlc, ItemId, Representation, SecretString};
use cy_sync::limits::{MAX_PINNED, SOFT_DELETE_MS};
use cy_sync::{
    Instruction, ItemState, LocalView, MemoryView, OpBody, PinState, Rejection, VerifiedOp, merge,
};
use proptest::prelude::*;

fn author(n: u8) -> DeviceId {
    device(n).device_id()
}

fn at(wall_ms: u64, device: u8) -> Hlc {
    Hlc::new(wall_ms, 0, DeviceTag([device; 8]))
}

fn op(from: u8, body: OpBody) -> VerifiedOp {
    VerifiedOp {
        author: author(from),
        seq: 1,
        body,
    }
}

fn push(item: ItemId, wall_ms: u64, reps: Vec<Representation>) -> OpBody {
    OpBody::Push {
        id: item,
        last_used: at(wall_ms, 1),
        reps,
    }
}

/// Merges and applies `body` from device 1; the instructions it gave.
fn apply(view: &mut MemoryView, body: OpBody) -> Vec<Instruction> {
    let instructions = merge(view, op(1, body), NOW_MS).unwrap();
    view.apply(instructions.clone());
    instructions
}

fn visible_texts(view: &MemoryView) -> Vec<String> {
    view.visible()
        .into_iter()
        .map(|(_, item)| item.reps[0].search_text().into_owned())
        .collect()
}

#[test]
fn a_new_item_is_stored_unpinned_and_shown() {
    let mut view = MemoryView::new(key(1));

    let instructions = apply(&mut view, push(id(1), 10, vec![text("demo")]));

    assert!(matches!(
        instructions.as_slice(),
        [Instruction::Insert { state, .. }] if state.pin.is_none()
    ));
    assert_eq!(visible_texts(&view), ["demo"]);
    assert_eq!(view.item(id(1)).unwrap().author, author(1));
}

#[test]
fn ids_never_change_content() {
    let mut view = MemoryView::new(key(1));
    apply(&mut view, push(id(1), 10, vec![text("demo")]));

    let changed = merge(&view, op(1, push(id(1), 20, vec![text("other")])), NOW_MS);
    let again = apply(&mut view, push(id(1), 20, vec![text("demo")]));

    assert_eq!(changed, Err(Rejection::ContentChanged));
    assert!(Rejection::ContentChanged.is_protocol_error());
    assert_eq!(
        again,
        [Instruction::SetState {
            local: id(1),
            state: ItemState::used(at(20, 1)),
        }]
    );
}

#[test]
fn same_content_from_another_device_keeps_the_local_item_and_its_forms() {
    let mut view = MemoryView::new(key(1));
    apply(&mut view, push(id(1), 10, vec![text("demo")]));
    let rich = Representation::RichText {
        rtf: None,
        html: Some(SecretString::from("<b>demo</b>")),
        plain: SecretString::from("demo"),
    };

    let instructions = apply(&mut view, push(id(2), 20, vec![rich]));

    assert_eq!(
        instructions[0],
        Instruction::Alias {
            id: id(2),
            local: id(1)
        }
    );
    assert_eq!(view.items().len(), 1);
    assert_eq!(view.item(id(2)).unwrap().reps, vec![text("demo")]);
    assert_eq!(view.item(id(1)).unwrap().state.last_used, at(20, 1));
}

#[test]
fn a_delete_before_its_item_hides_the_item_on_arrival() {
    let mut view = MemoryView::new(key(1));

    let early = apply(
        &mut view,
        OpBody::Delete {
            id: id(1),
            at: at(20, 2),
        },
    );
    let arrival = apply(&mut view, push(id(1), 10, vec![text("demo")]));

    assert!(matches!(early.as_slice(), [Instruction::SetPending { .. }]));
    assert!(matches!(
        arrival.as_slice(),
        [Instruction::Insert { .. }, Instruction::Hide { restorable_until_ms, .. }]
            if *restorable_until_ms == NOW_MS + SOFT_DELETE_MS
    ));
    assert!(visible_texts(&view).is_empty());
}

#[test]
fn tombstones_beat_earlier_updates_and_lose_to_later_ones() {
    let mut view = MemoryView::new(key(1));
    apply(&mut view, push(id(1), 10, vec![text("demo")]));

    apply(
        &mut view,
        OpBody::Delete {
            id: id(1),
            at: at(30, 2),
        },
    );
    let earlier = apply(
        &mut view,
        OpBody::Touch {
            id: id(1),
            last_used: at(20, 3),
        },
    );
    let later = apply(
        &mut view,
        OpBody::Touch {
            id: id(1),
            last_used: at(40, 3),
        },
    );

    assert!(
        earlier
            .iter()
            .all(|i| !matches!(i, Instruction::Show { .. }))
    );
    assert!(later.contains(&Instruction::Show { local: id(1) }));
    assert_eq!(visible_texts(&view), ["demo"]);
}

#[test]
fn the_last_pin_wins() {
    let mut view = MemoryView::new(key(1));
    apply(&mut view, push(id(1), 10, vec![text("demo")]));

    apply(
        &mut view,
        OpBody::Pin {
            id: id(1),
            pinned: true,
            at: at(30, 2),
        },
    );
    let older = apply(
        &mut view,
        OpBody::Pin {
            id: id(1),
            pinned: false,
            at: at(20, 3),
        },
    );

    assert!(older.is_empty());
    assert_eq!(
        view.item(id(1)).unwrap().state.pin,
        Some(PinState {
            at: at(30, 2),
            pinned: true
        })
    );
}

#[test]
fn a_clear_removes_unpinned_items_at_or_before_its_watermark() {
    let mut view = MemoryView::new(key(1));
    apply(&mut view, push(id(1), 10, vec![text("old")]));
    apply(&mut view, push(id(2), 20, vec![text("pinned")]));
    apply(&mut view, push(id(3), 40, vec![text("new")]));
    apply(
        &mut view,
        OpBody::Pin {
            id: id(2),
            pinned: true,
            at: at(25, 1),
        },
    );

    apply(
        &mut view,
        OpBody::Clear {
            watermark: at(30, 2),
        },
    );
    let older_clear = apply(
        &mut view,
        OpBody::Clear {
            watermark: at(15, 3),
        },
    );
    let late = apply(&mut view, push(id(4), 5, vec![text("late")]));

    let mut texts = visible_texts(&view);
    texts.sort();
    assert_eq!(texts, ["new", "pinned"]);
    assert!(older_clear.is_empty());
    assert!(matches!(
        late.as_slice(),
        [Instruction::Insert { .. }, Instruction::Hide { .. }]
    ));
    assert_eq!(view.watermark(), Some(at(30, 2)));
}

#[test]
fn unpinning_after_a_clear_hides_the_item() {
    let mut view = MemoryView::new(key(1));
    apply(&mut view, push(id(1), 10, vec![text("demo")]));
    apply(
        &mut view,
        OpBody::Pin {
            id: id(1),
            pinned: true,
            at: at(12, 1),
        },
    );
    apply(
        &mut view,
        OpBody::Clear {
            watermark: at(30, 2),
        },
    );

    let unpinned = apply(
        &mut view,
        OpBody::Pin {
            id: id(1),
            pinned: false,
            at: at(40, 1),
        },
    );

    assert!(matches!(unpinned.last(), Some(Instruction::Hide { .. })));
}

#[test]
fn a_pin_before_its_item_is_applied_on_arrival() {
    let mut view = MemoryView::new(key(1));

    apply(
        &mut view,
        OpBody::Pin {
            id: id(1),
            pinned: true,
            at: at(20, 2),
        },
    );
    apply(
        &mut view,
        OpBody::Touch {
            id: id(1),
            last_used: at(25, 2),
        },
    );
    let arrival = apply(&mut view, push(id(1), 10, vec![text("demo")]));

    assert!(matches!(
        arrival.as_slice(),
        [Instruction::Insert { state, .. }, Instruction::SetState { .. }]
            if state.pin.is_none() && state.last_used == at(25, 2)
    ));
    assert!(view.item(id(1)).unwrap().state.is_pinned());
}

#[test]
fn redirects_join_only_items_with_the_same_content() {
    let mut view = MemoryView::new(key(1));
    apply(&mut view, push(id(1), 10, vec![text("one")]));
    apply(&mut view, push(id(2), 20, vec![text("two")]));
    let redirect = |from: u8, to: u8| OpBody::Redirect {
        from: id(from),
        to: id(to),
        at: at(30, 2),
    };

    assert_eq!(
        merge(&view, op(2, redirect(1, 2)), NOW_MS),
        Err(Rejection::RedirectMismatch)
    );
    assert!(apply(&mut view, redirect(1, 9)).is_empty());
    assert!(apply(&mut view, redirect(1, 1)).is_empty());
}

/// A view whose two items share content: only a redirect can make that happen after the fact,
/// for example when the engine's dedup missed one.
#[test]
fn a_redirect_folds_duplicates_into_the_target() {
    let mut view = MemoryView::new(key(1));
    apply(&mut view, push(id(1), 10, vec![text("demo")]));
    let fingerprint = view.item(id(1)).unwrap().fingerprint;
    view.apply(vec![Instruction::Insert {
        id: id(2),
        author: author(2),
        reps: vec![text("demo")],
        fingerprint,
        state: ItemState::used(at(20, 2)),
    }]);
    view.apply(vec![Instruction::Alias {
        id: id(3),
        local: id(1),
    }]);

    let folded = apply(
        &mut view,
        OpBody::Redirect {
            from: id(1),
            to: id(2),
            at: at(30, 2),
        },
    );

    assert_eq!(
        folded[0],
        Instruction::Fold {
            from: id(1),
            into: id(2)
        }
    );
    assert_eq!(view.items().len(), 1);
    assert_eq!(view.entry(id(3)).unwrap().id, id(2));
    assert_eq!(view.entry(id(1)).unwrap().id, id(2));
}

#[test]
fn evicted_items_are_never_imported_again() {
    let mut view = MemoryView::new(key(1));
    apply(&mut view, push(id(1), 10, vec![text("demo")]));
    apply(&mut view, push(id(2), 10, vec![text("demo")]));

    view.evict(id(2));
    view.evict(id(9));

    assert!(view.is_evicted(id(1)) && view.is_evicted(id(2)));
    assert!(apply(&mut view, push(id(1), 50, vec![text("demo")])).is_empty());
    assert!(
        apply(
            &mut view,
            OpBody::Touch {
                id: id(2),
                last_used: at(60, 2)
            }
        )
        .is_empty()
    );
    assert!(view.items().is_empty());
}

#[test]
fn pins_stop_at_the_limit_without_losing_items() {
    let mut view = MemoryView::new(key(1));
    let mut n = 0u64;
    for first in 0..=u8::MAX {
        for second in 0..2u8 {
            if n == u64::try_from(MAX_PINNED).unwrap() {
                break;
            }
            let item =
                ItemId::from_bytes([first, second, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7]);
            apply(&mut view, push(item, 10, vec![text(&format!("demo-{n}"))]));
            apply(
                &mut view,
                OpBody::Pin {
                    id: item,
                    pinned: true,
                    at: at(20, 1),
                },
            );
            n += 1;
        }
    }
    assert_eq!(view.pinned_count(), MAX_PINNED);

    let extra = id(1);
    apply(
        &mut view,
        OpBody::Pin {
            id: extra,
            pinned: true,
            at: at(20, 2),
        },
    );
    let arrival = apply(&mut view, push(extra, 10, vec![text("extra")]));
    apply(&mut view, push(id(2), 10, vec![text("another")]));

    assert_eq!(arrival.len(), 1);
    assert!(!view.item(extra).unwrap().state.is_pinned());
    assert_eq!(
        merge(
            &view,
            op(
                2,
                OpBody::Pin {
                    id: id(2),
                    pinned: true,
                    at: at(30, 2)
                }
            ),
            NOW_MS
        ),
        Err(Rejection::PinnedLimit)
    );
    assert!(!Rejection::PinnedLimit.is_protocol_error());
}

#[test]
fn a_push_without_content_is_refused() {
    let view = MemoryView::new(key(1));

    assert!(merge(&view, op(1, push(id(1), 10, Vec::new())), NOW_MS).is_err());
}

// ---- The algebra ----------------------------------------------------------------------------

/// Item ids 0–5; ids 0 and 4, and 1 and 5, have the same content (as if copied on two devices).
fn content_of(item: u8) -> Vec<Representation> {
    vec![text(&format!("demo-{}", item % 4))]
}

fn arb_op() -> impl Strategy<Value = (u8, OpBody)> {
    let stamp = (1u64..60, 1u8..4).prop_map(|(wall, device)| at(wall, device));
    let item = 0u8..6;
    let body = prop_oneof![
        3 => (item.clone(), stamp.clone()).prop_map(|(n, last_used)| OpBody::Push {
            id: id(n),
            last_used,
            reps: content_of(n),
        }),
        2 => (item.clone(), stamp.clone()).prop_map(|(n, last_used)| OpBody::Touch { id: id(n), last_used }),
        2 => (item.clone(), stamp.clone()).prop_map(|(n, at)| OpBody::Delete { id: id(n), at }),
        2 => (item.clone(), any::<bool>(), stamp.clone())
            .prop_map(|(n, pinned, at)| OpBody::Pin { id: id(n), pinned, at }),
        1 => stamp.clone().prop_map(|watermark| OpBody::Clear { watermark }),
        1 => (item.clone(), item, stamp).prop_map(|(from, to, at)| OpBody::Redirect {
            from: id(from),
            to: id(to),
            at,
        }),
    ];
    (1u8..4, body)
}

type Snapshot = (
    BTreeMap<String, (Hlc, Option<Hlc>, Option<PinState>, bool)>,
    Option<Hlc>,
);

/// The history after `ops`. A rejected operation (a redirect between different contents)
/// changes nothing, whenever it arrives.
fn run(ops: &[(u8, OpBody)]) -> MemoryView {
    let mut view = MemoryView::new(key(1));
    for (from, body) in ops {
        if let Ok(instructions) = merge(&view, op(*from, body.clone()), NOW_MS) {
            view.apply(instructions);
        }
    }
    view
}

fn snapshot(view: &MemoryView) -> Snapshot {
    let items = view
        .items()
        .into_iter()
        .map(|(_, item)| {
            // Soft deletes always follow the state.
            assert_eq!(item.hidden, !item.state.is_visible(view.watermark()));
            (
                item.reps[0].search_text().into_owned(),
                (
                    item.state.last_used,
                    item.state.deleted_at,
                    item.state.pin,
                    item.hidden,
                ),
            )
        })
        .collect();
    (items, view.watermark())
}

fn arb_ops() -> impl Strategy<Value = Vec<(u8, OpBody)>> {
    prop::collection::vec(arb_op(), 0..40)
}

proptest! {
    #[test]
    fn order_does_not_matter(
        (ops, shuffled) in arb_ops().prop_flat_map(|ops| (Just(ops.clone()), Just(ops).prop_shuffle()))
    ) {
        prop_assert_eq!(snapshot(&run(&ops)), snapshot(&run(&shuffled)));
    }

    #[test]
    fn applying_again_changes_nothing(ops in arb_ops()) {
        let twice: Vec<_> = ops.iter().chain(&ops).cloned().collect();
        let view = run(&ops);
        let again = ops
            .iter()
            .flat_map(|(from, body)| merge(&view, op(*from, body.clone()), NOW_MS).unwrap_or_default())
            .count();

        prop_assert_eq!(snapshot(&run(&ops)), snapshot(&run(&twice)));
        prop_assert_eq!(again, 0);
    }

    #[test]
    fn grouping_does_not_matter(a in arb_ops(), b in arb_ops(), c in arb_ops()) {
        // ((a ∪ b) ∪ c) on one device, (a ∪ (b ∪ c)) delivered in another grouping and order on
        // another, with some operations delivered twice.
        let left: Vec<_> = a.iter().chain(&b).chain(&c).cloned().collect();
        let right: Vec<_> = c.iter().chain(&b).chain(&a).chain(&b).cloned().collect();

        prop_assert_eq!(snapshot(&run(&left)), snapshot(&run(&right)));
    }
}
