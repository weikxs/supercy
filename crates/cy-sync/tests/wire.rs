//! The sync wire format: round trips, signatures, chunks and the strict decoder's limits.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "tests fail loudly"
)]

mod common;

use ciborium::Value;
use common::{GROUP, NOW_MS, device, id, image, png_bytes, push, signed, stamp, text};
use cy_model::{DeviceTag, Hlc, ImageFormat, Representation, SecretBytes, SecretString};
use cy_sync::limits::{MAX_BATCH_OPS, MAX_DEPTH, MAX_FRAME_BYTES, MAX_MESSAGE_BYTES};
use cy_sync::{
    CatchUpBatch, CatchUpRequest, Chunk, DecodeError, Hello, Message, MessageTooLarge, OpAuthor,
    OpBody, Reassembler,
};
use proptest::prelude::*;

fn every_rep() -> Vec<Representation> {
    vec![
        text("Hello from Supercy"),
        Representation::RichText {
            rtf: Some(SecretBytes::from(&b"{\\rtf1 demo}"[..])),
            html: Some(SecretString::from("<b>demo</b>")),
            plain: SecretString::from("demo"),
        },
        Representation::RichText {
            rtf: None,
            html: None,
            plain: SecretString::from("bare"),
        },
        Representation::Url {
            url: SecretString::from("https://example.com"),
            title: Some(SecretString::from("Example")),
        },
        Representation::Url {
            url: SecretString::from("https://example.com/b"),
            title: None,
        },
        image(ImageFormat::Jpeg, vec![0xff, 0xd8]),
        Representation::FileRef {
            names: vec!["a.txt".into()],
        },
    ]
}

fn every_body() -> Vec<OpBody> {
    let author = device(1);
    let at = stamp(&author, NOW_MS);
    vec![
        push(id(1), at, every_rep()),
        OpBody::Touch {
            id: id(1),
            last_used: at,
        },
        OpBody::Delete { id: id(2), at },
        OpBody::Clear { watermark: at },
        OpBody::Pin {
            id: id(3),
            pinned: true,
            at,
        },
        OpBody::Redirect {
            from: id(4),
            to: id(5),
            at,
        },
    ]
}

fn round_trip(message: &Message) -> Message {
    Message::decode(&message.encode()).unwrap()
}

fn encode_value(value: &Value) -> Vec<u8> {
    let mut bytes = Vec::new();
    ciborium::ser::into_writer(value, &mut bytes).unwrap();
    bytes
}

fn int(n: u64) -> Value {
    Value::Integer(n.into())
}

#[test]
fn every_message_kind_round_trips() {
    let author = device(1);
    let ops: Vec<_> = every_body()
        .into_iter()
        .zip(1u64..)
        .map(|(body, seq)| signed(&author, seq, body))
        .collect();
    let mut messages = vec![
        Message::Hello(Hello::new(7)),
        Message::CatchUpRequest(CatchUpRequest { after_seq: 9 }),
        Message::CatchUpBatch(CatchUpBatch {
            ops: ops.clone(),
            through_seq: 12,
            more: true,
        }),
        Message::Chunk(Chunk {
            index: 1,
            count: 2,
            bytes: vec![1, 2, 3],
        }),
    ];
    messages.extend(ops.into_iter().map(Message::Op));

    for message in messages {
        assert_eq!(round_trip(&message), message);
    }
}

#[test]
fn signatures_cover_the_group_author_number_and_body() {
    let author = device(1);
    let op = signed(&author, 1, every_body().remove(1));

    let mut other_seq = op.clone();
    other_seq.seq = 2;
    let mut other_body = op.clone();
    other_body.body = OpBody::Touch {
        id: id(9),
        last_used: stamp(&author, NOW_MS),
    };
    let mut other_author = op.clone();
    other_author.author = device(2).device_id();

    assert!(op.verify(&GROUP));
    assert!(!op.verify(&[0x43; 16]));
    assert!(!other_seq.verify(&GROUP));
    assert!(!other_body.verify(&GROUP));
    assert!(!other_author.verify(&GROUP));
}

#[test]
fn an_author_numbers_its_operations_from_one() {
    let author = device(1);
    let body = OpBody::Clear {
        watermark: stamp(&author, NOW_MS),
    };

    let (next, first) = OpAuthor::new().issue(&author, &GROUP, body.clone());
    let (last, second) = next.issue(&author, &GROUP, body);

    assert_eq!((first.seq, second.seq), (1, 2));
    assert_eq!(last.last_seq(), 2);
    assert_eq!(OpAuthor::resume(41).last_seq(), 41);
    assert!(second.verify(&GROUP));
}

#[test]
fn hellos_agree_on_the_newest_common_version() {
    let ours = Hello::new(0);
    let newer = Hello {
        min_version: 1,
        max_version: 3,
        received_seq: 0,
    };
    let future = Hello {
        min_version: 2,
        max_version: 3,
        received_seq: 0,
    };

    assert_eq!(ours.common_version(&newer), Some(1));
    assert_eq!(ours.common_version(&future), None);
}

#[test]
fn large_messages_travel_in_chunks() {
    let author = device(1);
    let big = png_bytes(4, 4, 2 * 1024 * 1024);
    let message = Message::Op(signed(
        &author,
        1,
        push(
            id(1),
            stamp(&author, NOW_MS),
            vec![image(ImageFormat::Png, big)],
        ),
    ));

    let frames = message.frames().unwrap();
    let mut reassembler = Reassembler::default();
    let mut whole = None;
    for frame in &frames {
        assert!(frame.len() <= MAX_FRAME_BYTES);
        let Message::Chunk(chunk) = Message::decode(frame).unwrap() else {
            panic!("expected a chunk");
        };
        whole = reassembler.push(chunk).unwrap();
    }

    assert_eq!(frames.len(), 3);
    assert_eq!(whole, Some(message.clone()));
    assert!(format!("{reassembler:?}").contains("received: 0"));

    // Kept whole (an operation log), it is read back in one piece; as a frame it is refused.
    let encoded = message.encode();
    assert_eq!(Message::decode(&encoded), Err(DecodeError::TooLarge));
    assert_eq!(Message::decode_whole(&encoded).unwrap(), message);
}

#[test]
fn whole_messages_have_the_message_limit() {
    let too_big = vec![0u8; MAX_MESSAGE_BYTES + 1];
    assert_eq!(Message::decode_whole(&too_big), Err(DecodeError::TooLarge));
    assert!(
        Message::decode_whole(&[0xA0]).is_err(),
        "an empty map is not a message"
    );
}

#[test]
fn small_messages_are_one_frame_and_huge_ones_are_refused() {
    let author = device(1);
    let huge = png_bytes(4, 4, MAX_MESSAGE_BYTES);
    let message = Message::Op(signed(
        &author,
        1,
        push(
            id(1),
            stamp(&author, NOW_MS),
            vec![image(ImageFormat::Png, huge)],
        ),
    ));

    assert_eq!(Message::Hello(Hello::new(1)).frames().unwrap().len(), 1);
    assert_eq!(message.frames(), Err(MessageTooLarge));
}

fn chunk(index: u16, count: u16, bytes: &[u8]) -> Chunk {
    Chunk {
        index,
        count,
        bytes: bytes.to_vec(),
    }
}

#[test]
fn chunks_out_of_order_or_inconsistent_are_refused() {
    let hello = Message::Hello(Hello::new(3)).encode();
    let (first, second) = hello.split_at(hello.len() / 2);
    let nested = Message::Chunk(chunk(0, 2, &[1])).encode();
    let (nested_head, nested_tail) = nested.split_at(nested.len() / 2);

    let mut reassembler = Reassembler::default();
    assert_eq!(
        reassembler.push(chunk(1, 2, first)),
        Err(DecodeError::Malformed)
    );
    assert_eq!(
        reassembler.push(chunk(0, 1, first)),
        Err(DecodeError::Malformed)
    );
    assert_eq!(
        reassembler.push(chunk(0, 2, &[])),
        Err(DecodeError::Malformed)
    );
    assert_eq!(reassembler.push(chunk(0, 2, first)), Ok(None));
    assert_eq!(
        reassembler.push(chunk(1, 3, second)),
        Err(DecodeError::Malformed)
    );
    // It started over: the second half alone is not a message.
    assert_eq!(reassembler.push(chunk(0, 2, first)), Ok(None));
    assert_eq!(
        reassembler.push(chunk(1, 2, second)),
        Ok(Some(Message::Hello(Hello::new(3))))
    );
    assert_eq!(reassembler.push(chunk(0, 2, nested_head)), Ok(None));
    assert_eq!(
        reassembler.push(chunk(1, 2, nested_tail)),
        Err(DecodeError::Malformed)
    );
    let half = vec![0; MAX_MESSAGE_BYTES / 2 + 1];
    assert_eq!(reassembler.push(chunk(0, 2, &half)), Ok(None));
    assert_eq!(
        reassembler.push(chunk(1, 2, &half)),
        Err(DecodeError::TooLarge)
    );
}

#[test]
fn frames_over_the_limit_are_refused_before_reading() {
    let frame = vec![0; MAX_FRAME_BYTES + 1];

    assert_eq!(Message::decode(&frame), Err(DecodeError::TooLarge));
}

#[test]
fn other_versions_unknown_kinds_and_extra_keys_are_refused() {
    let envelope = |version: u64, kind: u64, body: Value| {
        Value::Map(vec![
            (int(0), int(version)),
            (int(1), int(kind)),
            (int(2), body),
        ])
    };
    let request = Value::Map(vec![(int(1), int(5))]);
    let extra = Value::Map(vec![(int(1), int(5)), (int(2), int(6))]);

    assert_eq!(
        Message::decode(&encode_value(&envelope(1, 3, request.clone()))),
        Ok(Message::CatchUpRequest(CatchUpRequest { after_seq: 5 }))
    );
    assert_eq!(
        Message::decode(&encode_value(&envelope(2, 3, request.clone()))),
        Err(DecodeError::Version(2))
    );
    assert_eq!(
        Message::decode(&encode_value(&envelope(1, 99, request))),
        Err(DecodeError::Malformed)
    );
    assert_eq!(
        Message::decode(&encode_value(&envelope(1, 3, extra))),
        Err(DecodeError::Malformed)
    );
    assert_eq!(Message::decode(b"\xa0"), Err(DecodeError::Malformed));
    assert_eq!(Message::decode(b"\xff"), Err(DecodeError::Malformed));
}

#[test]
fn deep_nesting_is_refused() {
    let mut value = int(0);
    for _ in 0..MAX_DEPTH {
        value = Value::Array(vec![value]);
    }

    assert_eq!(
        Message::decode(&encode_value(&value)),
        Err(DecodeError::TooDeep)
    );
}

#[test]
fn batches_hold_a_limited_number_of_operations() {
    let author = device(1);
    let op = signed(
        &author,
        1,
        OpBody::Clear {
            watermark: stamp(&author, NOW_MS),
        },
    );
    let batch = |count: usize| {
        Message::CatchUpBatch(CatchUpBatch {
            ops: vec![op.clone(); count],
            through_seq: 1,
            more: false,
        })
    };

    assert!(Message::decode(&batch(MAX_BATCH_OPS).encode()).is_ok());
    assert_eq!(
        Message::decode(&batch(MAX_BATCH_OPS + 1).encode()),
        Err(DecodeError::TooMany)
    );
}

#[test]
fn malformed_bodies_and_representations_are_refused() {
    let author = device(1);
    let good = Message::Op(signed(&author, 1, every_body().remove(0))).encode();
    let mut decoded: Value = ciborium::de::from_reader(&good[..]).unwrap();
    // Replace the body with a push that has no representations array.
    if let Value::Map(pairs) = &mut decoded
        && let Some((_, Value::Map(op))) = pairs.get_mut(2)
        && let Some((_, Value::Map(body))) = op.get_mut(2)
    {
        body.retain(|(key, _)| *key != int(3));
    }

    assert_eq!(
        Message::decode(&encode_value(&decoded)),
        Err(DecodeError::Malformed)
    );
}

fn arb_hlc() -> impl Strategy<Value = Hlc> {
    (any::<u64>(), any::<u32>(), any::<[u8; 8]>())
        .prop_map(|(wall, counter, device)| Hlc::new(wall, counter, DeviceTag(device)))
}

fn arb_rep() -> impl Strategy<Value = Representation> {
    prop_oneof![
        ".{0,16}".prop_map(|t| text(&t)),
        (".{0,8}", proptest::option::of(".{0,8}")).prop_map(|(url, title)| {
            Representation::Url {
                url: SecretString::new(url),
                title: title.map(SecretString::new),
            }
        }),
        (
            ".{0,8}",
            proptest::option::of(prop::collection::vec(any::<u8>(), 0..8)),
            proptest::option::of(".{0,8}")
        )
            .prop_map(|(plain, rtf, html)| Representation::RichText {
                rtf: rtf.map(SecretBytes::new),
                html: html.map(SecretString::new),
                plain: SecretString::new(plain),
            }),
        (
            prop::sample::select(vec![
                ImageFormat::Png,
                ImageFormat::Jpeg,
                ImageFormat::Tiff,
                ImageFormat::Gif
            ]),
            any::<u32>(),
            any::<u32>(),
            prop::collection::vec(any::<u8>(), 0..16)
        )
            .prop_map(|(format, width, height, bytes)| Representation::Image {
                format,
                width,
                height,
                bytes: SecretBytes::new(bytes),
            }),
        prop::collection::vec(".{0,8}", 0..4).prop_map(|names| Representation::FileRef { names }),
    ]
}

fn arb_body() -> impl Strategy<Value = OpBody> {
    let item = any::<[u8; 16]>().prop_map(cy_model::ItemId::from_bytes);
    prop_oneof![
        (
            item.clone(),
            arb_hlc(),
            prop::collection::vec(arb_rep(), 0..4)
        )
            .prop_map(|(id, last_used, reps)| OpBody::Push {
                id,
                last_used,
                reps
            }),
        (item.clone(), arb_hlc()).prop_map(|(id, last_used)| OpBody::Touch { id, last_used }),
        (item.clone(), arb_hlc()).prop_map(|(id, at)| OpBody::Delete { id, at }),
        arb_hlc().prop_map(|watermark| OpBody::Clear { watermark }),
        (item.clone(), any::<bool>(), arb_hlc()).prop_map(|(id, pinned, at)| OpBody::Pin {
            id,
            pinned,
            at
        }),
        (item.clone(), item, arb_hlc()).prop_map(|(from, to, at)| OpBody::Redirect {
            from,
            to,
            at
        }),
    ]
}

proptest! {
    #[test]
    fn any_operation_round_trips(body in arb_body(), seq in any::<u64>(), signature in any::<[u8; 32]>()) {
        let mut full = [0u8; 64];
        full[..32].copy_from_slice(&signature);
        let op = cy_sync::SignedOp {
            author: device(1).device_id(),
            seq,
            body,
            signature: full,
        };
        let message = Message::Op(op);

        prop_assert_eq!(round_trip(&message), message);
    }

    #[test]
    fn the_decoder_never_panics(bytes in prop::collection::vec(any::<u8>(), 0..256)) {
        let _ = Message::decode(&bytes);
    }
}
