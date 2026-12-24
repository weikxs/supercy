use std::net::{Ipv4Addr, Ipv6Addr};

use proptest::prelude::*;

use super::{
    MAX_PACKET, MAX_RECORDS, Message, Name, Question, RData, Record, WireError, encode, parse,
    rtype,
};

fn name(text: &str) -> Name {
    Name::parse(text).unwrap()
}

fn sample() -> Message {
    let service = name("_supercy._tcp.local.");
    let instance = service.child("s-0123456789ab").unwrap();
    let host = name("s-ba9876543210.local.");
    Message {
        is_response: true,
        questions: Vec::new(),
        records: vec![
            Record {
                name: service,
                ttl: 120,
                data: RData::Ptr(instance.clone()),
            },
            Record {
                name: instance.clone(),
                ttl: 120,
                data: RData::Srv {
                    port: 45_123,
                    target: host.clone(),
                },
            },
            Record {
                name: instance,
                ttl: 120,
                data: RData::Txt(vec![b"v=1".to_vec(), b"r=ABC".to_vec()]),
            },
            Record {
                name: host.clone(),
                ttl: 120,
                data: RData::A(Ipv4Addr::new(192, 168, 1, 20)),
            },
            Record {
                name: host,
                ttl: 0,
                data: RData::Aaaa(Ipv6Addr::new(0xfe80, 0, 0, 0, 1, 2, 3, 4)),
            },
        ],
    }
}

/// A header with the given counts, then `body`.
fn packet(flags: u16, questions: u16, answers: u16, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for value in [0, flags, questions, answers, 0, 0] {
        out.extend_from_slice(&u16::to_be_bytes(value));
    }
    out.extend_from_slice(body);
    out
}

#[test]
fn a_message_survives_encoding() {
    let message = sample();

    assert_eq!(parse(&encode(&message).unwrap()), Ok(message));
}

#[test]
fn a_query_survives_encoding() {
    let query = Message {
        is_response: false,
        questions: vec![Question {
            name: name("_supercy-pair._tcp.local."),
            qtype: rtype::PTR,
        }],
        records: Vec::new(),
    };

    assert_eq!(parse(&encode(&query).unwrap()), Ok(query));
}

#[test]
fn names_compare_without_regard_to_case() {
    assert_eq!(name("_Supercy._TCP.local"), name("_supercy._tcp.local."));
    assert_ne!(name("_supercy._tcp.local"), name("_supercy._udp.local"));
}

#[test]
fn a_backward_pointer_is_followed() {
    // Question 1: "a.local", question 2: "b" + pointer to "local" at offset 14.
    let body = [
        1, b'a', 5, b'l', b'o', b'c', b'a', b'l', 0, 0, 12, 0, 1, //
        1, b'b', 0xc0, 14, 0, 12, 0, 1,
    ];
    let message = parse(&packet(0, 2, 0, &body)).unwrap();

    assert_eq!(message.questions[1].name, name("b.local"));
}

#[test]
fn pointers_forward_to_themselves_or_into_the_header_are_refused() {
    // A pointer to itself (offset 12).
    let to_itself = packet(0, 1, 0, &[0xc0, 12, 0, 12, 0, 1]);
    // A pointer forward, past itself.
    let forward = packet(0, 1, 0, &[0xc0, 20, 0, 12, 0, 1, 0, 0, 1, b'a', 0]);
    // A pointer into the header.
    let header = packet(0, 1, 0, &[0xc0, 2, 0, 12, 0, 1]);
    // Two labels whose pointers point at each other: the second one points forward.
    let pair = packet(
        0,
        1,
        0,
        &[1, b'a', 0xc0, 16, 1, b'b', 0xc0, 12, 0, 12, 0, 1],
    );

    for bad in [to_itself, forward, header, pair] {
        assert_eq!(parse(&bad), Err(WireError::BadName), "{bad:?}");
    }
}

#[test]
fn reserved_label_kinds_and_long_names_are_refused() {
    let extended = packet(0, 1, 0, &[0x40, 0, 12, 0, 1]);
    assert_eq!(parse(&extended), Err(WireError::BadName));

    // 5 labels of 63 bytes: 320 bytes, over 255.
    let mut long = Vec::new();
    for _ in 0..5 {
        long.push(63);
        long.extend_from_slice(&[b'x'; 63]);
    }
    long.extend_from_slice(&[0, 0, 12, 0, 1]);
    assert_eq!(parse(&packet(0, 1, 0, &long)), Err(WireError::BadName));

    assert_eq!(Name::parse(&"x".repeat(64)), Err(WireError::BadName));
    assert_eq!(Name::parse("a..local"), Err(WireError::BadName));
    assert_eq!(Name::parse(""), Err(WireError::BadName));
}

#[test]
fn truncated_packets_are_refused() {
    let whole = encode(&sample()).unwrap();

    for len in 0..whole.len() {
        assert!(parse(&whole[..len]).is_err(), "{len}");
    }
}

#[test]
fn trailing_bytes_and_bad_lengths_are_refused() {
    let mut extra = encode(&sample()).unwrap();
    extra.push(0);
    assert_eq!(parse(&extra), Err(WireError::BadRecord));

    // An A record with five bytes of data.
    let body = [1, b'h', 0, 0, 1, 0, 1, 0, 0, 0, 120, 0, 5, 10, 0, 0, 1, 2];
    assert_eq!(
        parse(&packet(0x8400, 0, 1, &body)),
        Err(WireError::BadRecord)
    );

    // A PTR whose name ends before its data does.
    let body = [1, b'p', 0, 0, 12, 0, 1, 0, 0, 0, 120, 0, 4, 1, b'q', 0, 7];
    assert_eq!(
        parse(&packet(0x8400, 0, 1, &body)),
        Err(WireError::BadRecord)
    );
}

#[test]
fn too_many_entries_and_odd_packets_are_refused() {
    let records = u16::try_from(MAX_RECORDS + 1).unwrap();
    assert_eq!(
        parse(&packet(0x8400, 0, records, &[])),
        Err(WireError::TooMany)
    );
    assert_eq!(parse(&packet(0, 33, 0, &[])), Err(WireError::TooMany));
    // An update (opcode 5) and an error response.
    assert_eq!(
        parse(&packet(0x2800, 0, 0, &[])),
        Err(WireError::Unsupported)
    );
    assert_eq!(
        parse(&packet(0x8403, 0, 0, &[])),
        Err(WireError::Unsupported)
    );
    assert_eq!(parse(&vec![0; MAX_PACKET + 1]), Err(WireError::Unsupported));
}

#[test]
fn unknown_types_and_classes_are_skipped() {
    // A record of type 99 and an A record in class CH (3).
    let body = [
        1, b'h', 0, 0, 99, 0, 1, 0, 0, 0, 1, 0, 2, 7, 7, //
        1, b'h', 0, 0, 1, 0, 3, 0, 0, 0, 1, 0, 4, 10, 0, 0, 1,
    ];
    let message = parse(&packet(0x8400, 0, 2, &body)).unwrap();

    assert!(message.records.is_empty());
}

#[test]
fn txt_strings_are_bounded() {
    let mut data = Vec::new();
    for _ in 0..17 {
        data.extend_from_slice(&[1, b'k']);
    }
    let mut body = vec![1, b't', 0, 0, 16, 0, 1, 0, 0, 0, 1, 0];
    body.push(u8::try_from(data.len()).unwrap());
    body.extend_from_slice(&data);

    assert_eq!(parse(&packet(0x8400, 0, 1, &body)), Err(WireError::TooMany));

    let long = Record {
        name: name("t.local"),
        ttl: 1,
        data: RData::Txt(vec![vec![b'x'; 256]]),
    };
    let message = Message {
        is_response: true,
        questions: Vec::new(),
        records: vec![long],
    };
    assert_eq!(encode(&message), Err(WireError::BadRecord));
}

proptest! {
    #[test]
    fn any_bytes_parse_or_fail_without_panicking(bytes in proptest::collection::vec(any::<u8>(), 0..600)) {
        let _ = parse(&bytes);
    }

    #[test]
    fn any_header_with_random_body_is_bounded(
        flags in any::<u16>(),
        counts in proptest::array::uniform4(0u16..80),
        body in proptest::collection::vec(any::<u8>(), 0..400),
    ) {
        let mut bytes = Vec::new();
        for value in [0, flags, counts[0], counts[1], counts[2], counts[3]] {
            bytes.extend_from_slice(&value.to_be_bytes());
        }
        bytes.extend_from_slice(&body);
        if let Ok(message) = parse(&bytes) {
            prop_assert!(message.questions.len() <= super::MAX_QUESTIONS);
            prop_assert!(message.records.len() <= MAX_RECORDS);
        }
    }

    #[test]
    fn encoded_records_read_back(
        label in "[a-z0-9-]{1,20}",
        port in any::<u16>(),
        ttl in any::<u32>(),
        v4 in any::<[u8; 4]>(),
        txt in proptest::collection::vec(proptest::collection::vec(any::<u8>(), 1..40), 0..8),
    ) {
        let host = Name::parse("local").unwrap().child(&label).unwrap();
        let message = Message {
            is_response: true,
            questions: Vec::new(),
            records: vec![
                Record { name: host.clone(), ttl, data: RData::Srv { port, target: host.clone() } },
                Record { name: host.clone(), ttl, data: RData::A(Ipv4Addr::from(v4)) },
                Record { name: host, ttl, data: RData::Txt(txt) },
            ],
        };
        prop_assert_eq!(parse(&encode(&message).unwrap()), Ok(message));
    }
}
