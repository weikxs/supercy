use zeroize::Zeroizing;

use super::{InviteError, PAIR_CODE_DIGITS, PairInvite, new_code, new_random};

fn invite() -> PairInvite {
    PairInvite {
        addrs: vec!["192.168.0.20".parse().unwrap(), "fd12::5".parse().unwrap()],
        port: 51_234,
        short_fingerprint: "7F3A".to_owned(),
        window_random: [0x11; 16],
        secret: Zeroizing::new([0x22; 16]),
    }
}

#[test]
fn an_invite_survives_the_qr_code() {
    let text = invite().encode();

    assert!(text.starts_with("supercy-pair:1?"), "{}", &*text);
    assert_eq!(PairInvite::parse(&text), Ok(invite()));
}

#[test]
fn invites_with_public_addresses_or_bad_values_are_refused() {
    let good = invite().encode();
    let swap = |from: &str, to: &str| PairInvite::parse(&good.replacen(from, to, 1));

    assert_eq!(swap("192.168.0.20", "8.8.8.8"), Err(InviteError::NotLocal));
    assert_eq!(swap("192.168.0.20", "not-an-ip"), Err(InviteError::Invalid));
    assert_eq!(swap("p=51234", "p=0"), Err(InviteError::Invalid));
    assert_eq!(swap("p=51234", "p=x"), Err(InviteError::Invalid));
    assert_eq!(swap("f=7F3A", "f=7F3"), Err(InviteError::Invalid));
    assert_eq!(swap("r=", "r=A"), Err(InviteError::Invalid));
    assert_eq!(
        swap("supercy-pair:1", "supercy-pair:2"),
        Err(InviteError::Version)
    );
    assert_eq!(swap("1?", "1"), Err(InviteError::Invalid));
    assert_eq!(
        PairInvite::parse("https://example.com/?s=AAAA"),
        Err(InviteError::NotAnInvite)
    );
    assert_eq!(
        PairInvite::parse(&"x".repeat(2000)),
        Err(InviteError::Invalid)
    );
    let without = |key: &str| {
        good.split('&')
            .filter(|p| !p.starts_with(key))
            .collect::<Vec<_>>()
            .join("&")
    };
    assert_eq!(PairInvite::parse(&without("s=")), Err(InviteError::Invalid));
    let twice = format!("{}&p=1", &*good);
    assert_eq!(PairInvite::parse(&twice), Err(InviteError::Invalid));
    let no_addr = good.replacen("h=192.168.0.20&h=fd12::5&", "", 1);
    assert_eq!(PairInvite::parse(&no_addr), Err(InviteError::Invalid));
}

#[test]
fn debug_output_shows_no_secret() {
    let debug = format!("{:?}", invite());

    assert!(!debug.contains("34, 34"), "{debug}");
    assert!(debug.contains("51234"), "{debug}");
}

#[test]
fn codes_have_the_right_number_of_digits_and_vary() {
    let codes: Vec<String> = (0..50)
        .map(|_| new_code(PAIR_CODE_DIGITS).unwrap().to_string())
        .collect();

    assert!(
        codes
            .iter()
            .all(|c| c.len() == 8 && c.chars().all(|d| d.is_ascii_digit()))
    );
    let distinct: std::collections::BTreeSet<&String> = codes.iter().collect();
    assert!(distinct.len() > 40);
    assert_ne!(new_random().unwrap(), new_random().unwrap());
}
