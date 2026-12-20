use super::{
    AdvertError, Registration, SyncAdvert, VersionRange, device_hint, from_txt, random_label,
    recognise, to_txt,
};
use crate::session::slot::Slot;
use crate::session::testing::two_members;

fn sample() -> SyncAdvert {
    SyncAdvert {
        versions: VersionRange::ours(),
        nonce: [0xab; 16],
        hint: [0x5c; 8],
    }
}

fn with(key: &str, value: &str) -> Vec<(String, String)> {
    to_txt(&sample())
        .into_iter()
        .map(|(k, v)| {
            let v = if k == key { value.to_owned() } else { v };
            (k, v)
        })
        .collect()
}

#[test]
fn an_announcement_survives_the_txt_record_which_holds_only_versions_nonce_and_hint() {
    let txt = to_txt(&sample());
    let keys: Vec<&str> = txt.iter().map(|(k, _)| k.as_str()).collect();

    assert_eq!(keys, ["v", "r", "h"]);
    assert_eq!(from_txt(&txt), Ok(sample()));
    let mut extended = txt.clone();
    extended.push(("x".to_owned(), "later".to_owned()));
    assert_eq!(
        from_txt(&extended),
        Ok(sample()),
        "unknown keys are ignored"
    );
}

#[test]
fn version_ranges_are_read_and_records_without_a_common_version_refused() {
    assert_eq!(
        from_txt(&with("v", "1-3")).map(|a| a.versions),
        Ok(VersionRange { min: 1, max: 3 })
    );
    assert_eq!(from_txt(&with("v", "5-6")), Err(AdvertError::Version));
    for bad in ["", "0", "3-1", "x", "1-"] {
        assert_eq!(
            from_txt(&with("v", bad)),
            Err(AdvertError::Invalid),
            "{bad}"
        );
    }
    assert_eq!(from_txt(&with("r", "AAAA")), Err(AdvertError::Invalid));
    assert_eq!(from_txt(&with("h", "!!")), Err(AdvertError::Invalid));
    let ours = VersionRange::ours();
    assert_eq!(VersionRange::from_bytes(&ours.to_bytes()), Some(ours));
    assert_eq!(VersionRange::from_bytes(&[0; 7]), None);
    assert_eq!(
        ours.best_common(VersionRange { min: 1, max: 9 }),
        Some(ours.max)
    );
}

#[test]
fn members_recognise_each_other_in_adjacent_slots_and_strangers_do_not() {
    let (group, founder, member) = two_members();
    let key = *group.tag_key();
    let registration = Registration::new(Slot(10)).unwrap();
    let advert = registration.advert(&key, founder.device_id());
    let members = group.members();

    for now in [Slot(9), Slot(10), Slot(11)] {
        assert_eq!(
            recognise(&advert, &members, member.device_id(), &[&key], now),
            Some((founder.device_id(), Slot(10))),
        );
    }
    assert_eq!(
        recognise(&advert, &members, member.device_id(), &[&key], Slot(12)),
        None,
        "two slots later"
    );
    assert_eq!(
        recognise(&advert, &members, member.device_id(), &[&[9; 32]], Slot(10)),
        None,
        "another key"
    );
    assert_eq!(
        recognise(&advert, &members, founder.device_id(), &[&key], Slot(10)),
        None,
        "a device does not connect to itself"
    );
}

#[test]
fn each_registration_and_slot_has_new_names_and_a_new_hint() {
    let (group, founder, _) = two_members();
    let key = group.tag_key();
    let first = Registration::new(Slot(10)).unwrap();
    let again = Registration::new(Slot(10)).unwrap();
    let next = Registration::new(Slot(11)).unwrap();

    assert_ne!(first.instance, again.instance);
    assert_ne!(first.host, first.instance);
    assert_ne!(first.nonce, again.nonce);
    assert_ne!(
        first.advert(key, founder.device_id()).hint,
        again.advert(key, founder.device_id()).hint
    );
    assert_ne!(
        device_hint(key, founder.device_id(), Slot(10), &first.nonce),
        device_hint(key, founder.device_id(), Slot(11), &first.nonce)
    );
    assert_ne!(
        first.advert(key, founder.device_id()).hint,
        next.advert(key, founder.device_id()).hint
    );
    let label = random_label().unwrap();
    assert!(label.starts_with("s-") && label.len() == 14, "{label}");
}
