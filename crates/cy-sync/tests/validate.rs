//! Receive checks: every rejection rule, and how accepted content is changed on the way in.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "tests fail loudly"
)]

mod common;

use common::{
    GROUP, Members, NOW_MS, device, id, image, members, png_bytes, push, signed, stamp, text,
};
use cy_filter::{FilterPolicy, PatternSet};
use cy_link::identity::device_tag;
use cy_model::{
    DeviceTag, Hlc, ImageFormat, MAX_HLC_COUNTER, Representation, SecretBytes, SecretString,
};
use cy_sync::limits::{
    CATCH_UP_HORIZON_MS, MAX_ITEM_AHEAD_MS, MAX_SYNC_IMAGE_BYTES, MAX_WATERMARK_AHEAD_MS,
    TOMBSTONE_RETENTION_MS,
};
use cy_sync::{
    ContentRejection, Delivery, OpBody, ReceiveContext, Rejection, SignedOp, VerifiedOp, validate,
};

fn context<'a>(
    members: &'a Members,
    policy: &'a FilterPolicy,
    delivery: Delivery,
) -> ReceiveContext<'a> {
    ReceiveContext {
        group_id: &GROUP,
        members,
        policy,
        now_ms: NOW_MS,
        delivery,
    }
}

/// Validates `op` live, from a group of devices 1 and 2, with the default policy.
fn check(op: SignedOp) -> Result<VerifiedOp, Rejection> {
    check_with(op, &FilterPolicy::default(), Delivery::Live)
}

fn check_with(
    op: SignedOp,
    policy: &FilterPolicy,
    delivery: Delivery,
) -> Result<VerifiedOp, Rejection> {
    let group = members(&[&device(1), &device(2)]);
    validate(op, &context(&group, policy, delivery))
}

/// A push of `reps` by device 1, now.
fn push_of(reps: Vec<Representation>) -> SignedOp {
    let author = device(1);
    signed(&author, 1, push(id(1), stamp(&author, NOW_MS), reps))
}

/// The representations a push of `reps` is kept with.
fn kept(reps: Vec<Representation>) -> Vec<Representation> {
    match check(push_of(reps)).unwrap().body {
        OpBody::Push { reps, .. } => reps,
        other => panic!("expected a push, got {other:?}"),
    }
}

fn content_error(reps: Vec<Representation>) -> ContentRejection {
    match check(push_of(reps)) {
        Err(Rejection::Content(reason)) => reason,
        other => panic!("expected a content rejection, got {other:?}"),
    }
}

#[test]
fn a_members_signed_push_is_accepted_as_it_is() {
    let op = push_of(vec![text("Hello from Supercy")]);

    let verified = check(op.clone()).unwrap();

    assert_eq!(verified.author, op.author);
    assert_eq!(verified.seq, 1);
    assert_eq!(verified.body, op.body);
    assert_eq!(VerifiedOp::own(op.clone()), verified);
}

#[test]
fn operations_from_non_members_are_refused() {
    let stranger = device(9);
    let op = signed(
        &stranger,
        1,
        push(id(1), stamp(&stranger, NOW_MS), vec![text("x")]),
    );

    assert_eq!(check(op), Err(Rejection::NotMember));
    assert!(Rejection::NotMember.is_protocol_error());
}

#[test]
fn a_groups_member_table_answers_who_belongs() {
    let (group, founder) = cy_link::Group::found(cy_link::Platform::Linux, "Demo", NOW_MS).unwrap();
    let table = group.members();
    let check: &dyn cy_sync::MemberCheck = &table;

    assert!(check.is_member(founder.device_id()));
    assert!(!check.is_member(device(9).device_id()));
}

#[test]
fn tampered_operations_are_refused() {
    let mut op = push_of(vec![text("x")]);
    op.seq = 2;

    assert_eq!(check(op), Err(Rejection::BadSignature));
}

#[test]
fn stamps_must_be_the_authors() {
    let author = device(1);
    let foreign = Hlc::new(NOW_MS, 0, device_tag(device(2).device_id()));
    let op = signed(
        &author,
        1,
        OpBody::Delete {
            id: id(1),
            at: foreign,
        },
    );

    assert_eq!(check(op), Err(Rejection::ForeignStamp));
    let unknown = Hlc::new(NOW_MS, 0, DeviceTag([0; 8]));
    let op = signed(&author, 1, OpBody::Clear { watermark: unknown });
    assert_eq!(check(op), Err(Rejection::ForeignStamp));
}

#[test]
fn item_operations_may_be_at_most_ten_minutes_ahead() {
    let author = device(1);
    let touch = |ahead: u64| {
        signed(
            &author,
            1,
            OpBody::Touch {
                id: id(1),
                last_used: stamp(&author, NOW_MS + ahead),
            },
        )
    };
    let pin = signed(
        &author,
        1,
        OpBody::Pin {
            id: id(1),
            pinned: true,
            at: stamp(&author, NOW_MS + MAX_ITEM_AHEAD_MS + 1),
        },
    );

    assert!(check(touch(MAX_ITEM_AHEAD_MS)).is_ok());
    assert_eq!(
        check(touch(MAX_ITEM_AHEAD_MS + 1)),
        Err(Rejection::StampAhead)
    );
    assert_eq!(check(pin), Err(Rejection::StampAhead));
}

#[test]
fn deletes_and_clears_may_be_at_most_five_seconds_ahead() {
    let author = device(1);
    let delete = |ahead: u64| {
        signed(
            &author,
            1,
            OpBody::Delete {
                id: id(1),
                at: stamp(&author, NOW_MS + ahead),
            },
        )
    };
    let clear = |ahead: u64| {
        signed(
            &author,
            1,
            OpBody::Clear {
                watermark: stamp(&author, NOW_MS + ahead),
            },
        )
    };

    assert!(check(delete(MAX_WATERMARK_AHEAD_MS)).is_ok());
    assert!(check(clear(MAX_WATERMARK_AHEAD_MS)).is_ok());
    assert_eq!(
        check(delete(MAX_WATERMARK_AHEAD_MS + 1)),
        Err(Rejection::WatermarkAhead)
    );
    assert_eq!(check(clear(60_000)), Err(Rejection::WatermarkAhead));
    // An honest device with a clock ahead stamps deletes ahead too: they wait, the session
    // stays open. Only a stamp beyond what any operation may be is a protocol error.
    assert!(!Rejection::WatermarkAhead.is_protocol_error());
    assert!(Rejection::WatermarkAhead.is_deferred());
    assert_eq!(
        check(delete(MAX_ITEM_AHEAD_MS + 1)),
        Err(Rejection::StampAhead)
    );
    assert!(!Rejection::StampAhead.is_deferred());
}

#[test]
fn clock_counters_stay_below_two_to_the_sixteen() {
    let author = device(1);
    let tag = device_tag(author.device_id());
    let with_counter = |counter: u32| {
        signed(
            &author,
            1,
            OpBody::Touch {
                id: id(1),
                last_used: Hlc::new(NOW_MS, counter, tag),
            },
        )
    };

    assert!(check(with_counter(MAX_HLC_COUNTER)).is_ok());
    assert_eq!(
        check(with_counter(MAX_HLC_COUNTER + 1)),
        Err(Rejection::CounterOverflow)
    );
}

#[test]
fn catch_up_reaches_a_day_back_for_items_and_a_month_for_tombstones() {
    let author = device(1);
    let policy = FilterPolicy::default();
    let old_push = signed(
        &author,
        1,
        push(
            id(1),
            stamp(&author, NOW_MS - CATCH_UP_HORIZON_MS - 1),
            vec![text("x")],
        ),
    );
    let day_old_delete = signed(
        &author,
        2,
        OpBody::Delete {
            id: id(1),
            at: stamp(&author, NOW_MS - CATCH_UP_HORIZON_MS - 1),
        },
    );
    let ancient_pin = signed(
        &author,
        3,
        OpBody::Pin {
            id: id(1),
            pinned: false,
            at: stamp(&author, NOW_MS - TOMBSTONE_RETENTION_MS - 1),
        },
    );

    assert!(check_with(old_push.clone(), &policy, Delivery::Live).is_ok());
    assert_eq!(
        check_with(old_push, &policy, Delivery::CatchUp),
        Err(Rejection::OutsideHorizon)
    );
    assert!(check_with(day_old_delete, &policy, Delivery::CatchUp).is_ok());
    assert_eq!(
        check_with(ancient_pin, &policy, Delivery::CatchUp),
        Err(Rejection::OutsideHorizon)
    );
    assert!(!Rejection::OutsideHorizon.is_protocol_error());
}

#[test]
fn file_references_and_empty_or_crowded_items_are_refused() {
    let files = Representation::FileRef {
        names: vec!["report.txt".into()],
    };

    assert_eq!(
        content_error(vec![text("x"), files]),
        ContentRejection::FileRef
    );
    assert_eq!(content_error(Vec::new()), ContentRejection::Empty);
    assert_eq!(
        content_error(vec![text("x"); 9]),
        ContentRejection::TooManyReps
    );
    assert!(Rejection::Content(ContentRejection::FileRef).is_protocol_error());
}

#[test]
fn links_other_than_web_and_mail_become_plain_text() {
    let link = |url: &str| Representation::Url {
        url: SecretString::from(url),
        title: Some(SecretString::from("Title")),
    };

    assert_eq!(
        kept(vec![link("javascript:void")]),
        vec![text("javascript:void")]
    );
    assert_eq!(
        kept(vec![link("file:///etc/hosts")]),
        vec![text("file:///etc/hosts")]
    );
    assert_eq!(
        kept(vec![link("https://example.com")]),
        vec![link("https://example.com")]
    );
}

#[test]
fn rich_text_is_sanitized_and_dropped_when_unreadable() {
    let rich = |html: &str, rtf: &[u8]| Representation::RichText {
        rtf: Some(SecretBytes::from(rtf)),
        html: Some(SecretString::from(html)),
        plain: SecretString::from("demo"),
    };

    let clean = kept(vec![rich(
        "<b>demo</b><img src=\"http://example.com/p.png\">",
        &b"{\\rtf1 demo{\\pict 00}}"[..],
    )]);
    let unreadable = kept(vec![rich("<b title=\"open", &b"not rtf"[..])]);

    assert_eq!(
        clean,
        vec![Representation::RichText {
            rtf: Some(SecretBytes::from(&b"{\\rtf1 demo}"[..])),
            html: Some(SecretString::from("<b>demo</b>")),
            plain: SecretString::from("demo"),
        }]
    );
    assert_eq!(
        unreadable,
        vec![Representation::RichText {
            rtf: None,
            html: None,
            plain: SecretString::from("demo"),
        }]
    );
}

#[test]
fn only_png_and_jpeg_images_with_valid_headers_are_kept() {
    let jpeg = vec![
        0xff, 0xd8, 0xff, 0xc0, 0x00, 0x0b, 0x08, 0x00, 0x02, 0x00, 0x03, 0x01, 0x01, 0x11, 0x00,
    ];

    let png_kept = kept(vec![image(ImageFormat::Png, png_bytes(640, 480, 0))]);
    let jpeg_kept = kept(vec![image(ImageFormat::Jpeg, jpeg)]);

    assert!(matches!(
        png_kept.as_slice(),
        [Representation::Image {
            width: 640,
            height: 480,
            ..
        }]
    ));
    assert!(matches!(
        jpeg_kept.as_slice(),
        [Representation::Image {
            width: 3,
            height: 2,
            ..
        }]
    ));
    assert_eq!(
        content_error(vec![image(ImageFormat::Gif, b"GIF89a".to_vec())]),
        ContentRejection::ImageFormat
    );
    assert_eq!(
        content_error(vec![image(ImageFormat::Tiff, b"II*\0".to_vec())]),
        ContentRejection::ImageFormat
    );
    assert_eq!(
        content_error(vec![image(
            ImageFormat::Png,
            b"not a png at all, really".to_vec()
        )]),
        ContentRejection::ImageSignature
    );
}

#[test]
fn image_sizes_are_limited() {
    let png = |width: u32, height: u32, extra: usize| {
        image(ImageFormat::Png, png_bytes(width, height, extra))
    };
    let small_policy = FilterPolicy {
        max_image_bytes: 1_000,
        ..FilterPolicy::default()
    };

    assert_eq!(
        content_error(vec![png(16_385, 1, 0)]),
        ContentRejection::ImageDimensions
    );
    assert_eq!(
        content_error(vec![png(1, 0, 0)]),
        ContentRejection::ImageDimensions
    );
    assert_eq!(
        content_error(vec![png(1, 1, MAX_SYNC_IMAGE_BYTES)]),
        ContentRejection::ImageOverSyncLimit
    );
    assert_eq!(
        check_with(
            push_of(vec![png(1, 1, 2_000)]),
            &small_policy,
            Delivery::Live
        ),
        Err(Rejection::Content(ContentRejection::ImageTooLarge))
    );
    assert_eq!(kept(vec![png(16_384, 16_384, 0)]).len(), 1);
}

#[test]
fn the_receivers_own_filters_apply() {
    let short = FilterPolicy {
        max_text_bytes: 4,
        ..FilterPolicy::default()
    };
    let no_text = FilterPolicy {
        record_text: false,
        ..FilterPolicy::default()
    };
    let no_images = FilterPolicy {
        record_images: false,
        ..FilterPolicy::default()
    };
    let ignoring = FilterPolicy {
        ignore_patterns: PatternSet::new(&["^internal-".to_owned()]).unwrap(),
        ..FilterPolicy::default()
    };
    let rejection = |reps: Vec<Representation>, policy: &FilterPolicy| {
        check_with(push_of(reps), policy, Delivery::Live).unwrap_err()
    };
    let content = Rejection::Content;

    assert_eq!(
        rejection(vec![text("longer")], &short),
        content(ContentRejection::TextTooLarge)
    );
    assert_eq!(
        rejection(vec![text("x")], &no_text),
        content(ContentRejection::KindDisabled)
    );
    assert_eq!(
        rejection(
            vec![image(ImageFormat::Png, png_bytes(1, 1, 0))],
            &no_images
        ),
        content(ContentRejection::KindDisabled)
    );
    assert_eq!(
        rejection(vec![text("internal-plan")], &ignoring),
        content(ContentRejection::IgnoredPattern)
    );
    assert_eq!(
        rejection(vec![text("4111111111111111")], &FilterPolicy::default()),
        content(ContentRejection::Sensitive)
    );
    assert!(!content(ContentRejection::Sensitive).is_protocol_error());
    let off = FilterPolicy {
        detect_sensitive: false,
        ..FilterPolicy::default()
    };
    assert!(
        check_with(
            push_of(vec![text("4111111111111111")]),
            &off,
            Delivery::Live
        )
        .is_ok()
    );
}
