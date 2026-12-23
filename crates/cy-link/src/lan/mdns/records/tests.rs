use std::net::{IpAddr, Ipv6Addr};

use super::{Cache, RECORD_TTL, Service, query};
use crate::lan::mdns::wire::{Message, Name, Question, RData, Record, encode, parse, rtype};

const TYPE: &str = "_supercy._tcp.local.";

fn service() -> Service {
    Service::new(
        TYPE,
        "s-0123456789ab",
        "s-ba9876543210",
        45_123,
        vec![
            ("v".to_owned(), "1".to_owned()),
            ("r".to_owned(), "ABC".to_owned()),
        ],
    )
    .unwrap()
}

fn asking(name: &str, qtype: u16) -> Message {
    Message {
        is_response: false,
        questions: vec![Question {
            name: Name::parse(name).unwrap(),
            qtype,
        }],
        records: Vec::new(),
    }
}

fn v4(last: u8) -> IpAddr {
    IpAddr::from([192, 168, 1, last])
}

/// What travels: encoded and read back.
fn wire(message: &Message) -> Message {
    parse(&encode(message).unwrap()).unwrap()
}

#[test]
fn only_questions_about_our_own_names_are_answered() {
    let ours = service();
    let addrs = [v4(10)];

    for (name, qtype) in [
        (TYPE, rtype::PTR),
        (TYPE, rtype::ANY),
        ("s-0123456789ab._supercy._tcp.local.", rtype::SRV),
        ("s-0123456789ab._supercy._tcp.local.", rtype::TXT),
        ("s-ba9876543210.local.", rtype::A),
        ("s-ba9876543210.local.", rtype::AAAA),
    ] {
        assert!(
            ours.answer(&asking(name, qtype), &addrs).is_some(),
            "{name} {qtype}"
        );
    }
    for (name, qtype) in [
        ("_services._dns-sd._udp.local.", rtype::PTR),
        ("_supercy-pair._tcp.local.", rtype::PTR),
        ("_supercy._udp.local.", rtype::PTR),
        ("someone.local.", rtype::A),
        (TYPE, rtype::A),
        ("s-0123456789ab._supercy._tcp.local.", rtype::A),
        ("s-ffffffffffff._supercy._tcp.local.", rtype::SRV),
    ] {
        assert!(
            ours.answer(&asking(name, qtype), &addrs).is_none(),
            "{name} {qtype}"
        );
    }
}

#[test]
fn a_response_is_never_answered() {
    let mut response = asking(TYPE, rtype::PTR);
    response.is_response = true;

    assert!(service().answer(&response, &[v4(10)]).is_none());
}

#[test]
fn an_answer_holds_only_the_receiving_cards_addresses() {
    let answer = service()
        .answer(&asking(TYPE, rtype::PTR), &[v4(10)])
        .unwrap();
    let addresses: Vec<&RData> = answer
        .records
        .iter()
        .map(|r| &r.data)
        .filter(|d| matches!(d, RData::A(_) | RData::Aaaa(_)))
        .collect();

    assert_eq!(
        addresses,
        [&RData::A(std::net::Ipv4Addr::new(192, 168, 1, 10))]
    );
    assert!(answer.records.iter().all(|r| r.ttl == RECORD_TTL));
}

#[test]
fn a_browser_resolves_an_announcement() {
    let mut cache = Cache::new(Name::parse(TYPE).unwrap());
    let link_local = IpAddr::from(Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 7));
    let announced = wire(&service().announcement(&[v4(10), link_local], RECORD_TTL));

    let found = cache.absorb(&announced, 4, 1_000);

    assert_eq!(found.len(), 1);
    assert_eq!(found[0].instance, "s-0123456789ab._supercy._tcp.local.");
    assert_eq!(found[0].port, 45_123);
    assert_eq!(found[0].txt, service().txt);
    assert_eq!(found[0].addrs, vec![(v4(10), None), (link_local, Some(4))]);
}

#[test]
fn an_unchanged_instance_is_reported_again_only_after_a_while() {
    let mut cache = Cache::new(Name::parse(TYPE).unwrap());
    let announced = wire(&service().announcement(&[v4(10)], RECORD_TTL));

    assert_eq!(cache.absorb(&announced, 4, 1_000).len(), 1);
    assert!(cache.absorb(&announced, 4, 1_500).is_empty());
    assert_eq!(cache.absorb(&announced, 4, 2_100).len(), 1);
    let moved = wire(&service().announcement(&[v4(11)], RECORD_TTL));
    assert_eq!(cache.absorb(&moved, 4, 2_200).len(), 1, "a new address");
}

#[test]
fn a_goodbye_forgets_the_instance_and_records_expire() {
    let mut cache = Cache::new(Name::parse(TYPE).unwrap());
    let announced = wire(&service().announcement(&[v4(10)], RECORD_TTL));
    cache.absorb(&announced, 4, 1_000);

    let goodbye = wire(&service().announcement(&[v4(10)], 0));
    assert!(cache.absorb(&goodbye, 4, 1_100).is_empty());
    // Only an address record comes back: the instance is gone.
    let address_only = Message {
        is_response: true,
        questions: Vec::new(),
        records: announced.records[3..].to_vec(),
    };
    assert!(cache.absorb(&address_only, 4, 1_200).is_empty());

    cache.absorb(&announced, 4, 2_000);
    let later = 2_000 + u64::from(RECORD_TTL) * 1000 + 1;
    assert!(cache.absorb(&address_only, 4, later).is_empty(), "expired");
}

#[test]
fn other_types_queries_and_odd_labels_are_not_kept() {
    let mut cache = Cache::new(Name::parse(TYPE).unwrap());
    let pair = Service::new("_supercy-pair._tcp.local.", "w-1", "w-2", 1, Vec::new()).unwrap();
    assert!(
        cache
            .absorb(&wire(&pair.announcement(&[v4(10)], RECORD_TTL)), 4, 1)
            .is_empty()
    );

    let mut as_query = wire(&service().announcement(&[v4(10)], RECORD_TTL));
    as_query.is_response = false;
    assert!(cache.absorb(&as_query, 4, 1).is_empty());

    let odd = Service::new(TYPE, "my_device", "h", 1, Vec::new()).unwrap();
    assert!(
        cache
            .absorb(&wire(&odd.announcement(&[v4(10)], RECORD_TTL)), 4, 1)
            .is_empty()
    );
}

#[test]
fn the_cache_is_bounded() {
    let mut cache = Cache::new(Name::parse(TYPE).unwrap());
    for n in 0..100u32 {
        let one = Service::new(TYPE, &format!("s-{n}"), &format!("h-{n}"), 1, Vec::new()).unwrap();
        cache.absorb(&wire(&one.announcement(&[v4(10)], RECORD_TTL)), 4, 1);
    }
    let flood: Vec<Record> = (0..60u8)
        .map(|n| Record {
            name: Name::parse("h-99.local").unwrap(),
            ttl: RECORD_TTL,
            data: RData::A(std::net::Ipv4Addr::new(192, 168, 1, n)),
        })
        .collect();
    let found = cache.absorb(
        &Message {
            is_response: true,
            questions: Vec::new(),
            records: flood,
        },
        4,
        2,
    );

    assert!(cache.instances.len() <= super::MAX_INSTANCES);
    assert!(cache.hosts.len() <= super::MAX_HOSTS);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].addrs.len(), super::MAX_HOST_ADDRS);
}

#[test]
fn a_browser_asks_for_its_service_type() {
    let asked = query(&Name::parse(TYPE).unwrap());

    assert!(service().answer(&asked, &[v4(10)]).is_some());
    assert_eq!(wire(&asked), asked);
}
