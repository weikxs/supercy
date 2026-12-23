use tokio::io::{AsyncReadExt, AsyncWriteExt, duplex};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use super::code::{CodeCheck, CodeError, Secret, confirm_code};
use super::hello::{Hello, HelloError, common_version};
use super::introduction::{Introduction, Role, proof_message};
use super::noise::{
    ChannelError, Purpose, SecureChannel, accept_noise, connect_noise, refuse_busy,
};
use super::{MAX_MESSAGE, PROTOCOL_VERSION};
use crate::identity::Identity;
use crate::membership::Platform;

const WINDOW: [u8; 16] = [0x17; 16];

fn key(n: u8) -> StaticSecret {
    StaticSecret::from([n; 32])
}

type Pipe = tokio::io::DuplexStream;
type Connected = ((SecureChannel<Pipe>, Hello), (SecureChannel<Pipe>, Hello));

/// Opener (key 1) and joiner (key 2) after the handshake, with these purposes and windows.
async fn handshake(
    (open_purpose, open_window): (Purpose, [u8; 16]),
    (join_purpose, join_window): (Purpose, [u8; 16]),
) -> (
    Result<(SecureChannel<Pipe>, Hello), ChannelError>,
    Result<(SecureChannel<Pipe>, Hello), ChannelError>,
) {
    let (a, b) = duplex(1 << 16);
    let (opener, joiner) = (key(1), key(2));
    let hello = Hello::ours();
    let open = accept_noise(a, open_purpose, &open_window, &opener, &hello);
    let join = connect_noise(b, join_purpose, &join_window, &joiner, &hello);
    tokio::join!(open, join)
}

async fn connected() -> Connected {
    let pair = (Purpose::Pair, WINDOW);
    let (open, join) = handshake(pair, pair).await;
    (open.unwrap(), join.unwrap())
}

#[tokio::test]
async fn both_sides_learn_the_keys_the_other_proved_and_the_same_hash() {
    let ((opener, joiner_hello), (joiner, opener_hello)) = connected().await;

    assert_eq!(joiner_hello.versions, vec![PROTOCOL_VERSION]);
    assert_eq!(opener_hello, Hello::ours());
    assert_eq!(opener.remote_static(), PublicKey::from(&key(2)).to_bytes());
    assert_eq!(joiner.remote_static(), PublicKey::from(&key(1)).to_bytes());
    assert_eq!(opener.handshake_hash(), joiner.handshake_hash());
}

#[tokio::test]
async fn messages_of_any_size_up_to_the_limit_arrive_intact() {
    let ((mut opener, _), (mut joiner, _)) = connected().await;
    let big: Vec<u8> = (0..300_000u32).map(|n| (n % 251) as u8).collect();

    let (sent, received) = tokio::join!(opener.send(&big), joiner.recv());
    sent.unwrap();
    assert_eq!(received.unwrap().as_slice(), big.as_slice());
    let (sent, received) = tokio::join!(joiner.send(b""), opener.recv());
    sent.unwrap();
    assert!(received.unwrap().is_empty());
    assert!(matches!(
        opener.send(&vec![0; MAX_MESSAGE + 1]).await,
        Err(ChannelError::TooLarge)
    ));
}

#[tokio::test]
async fn a_connection_for_another_window_or_purpose_fails_the_handshake() {
    let (open, join) = handshake((Purpose::Pair, WINDOW), (Purpose::Pair, [0x18; 16])).await;
    assert!(open.is_err() || join.is_err());

    let (open, join) = handshake((Purpose::Session, WINDOW), (Purpose::Pair, WINDOW)).await;
    assert!(open.is_err() || join.is_err());
}

#[tokio::test]
async fn a_tampered_frame_is_rejected() {
    let (a, mut wire) = duplex(1 << 16);
    let (b, mut wire_b) = duplex(1 << 16);
    // Relay everything, flipping one bit in the first data frame from the joiner.
    let relay = tokio::spawn(async move {
        let mut frames = 0;
        loop {
            tokio::select! {
                read = read_frame(&mut wire_b) => {
                    let Some(mut frame) = read else { break };
                    frames += 1;
                    if frames == 3 { let last = frame.len() - 1; frame[last] ^= 1; }
                    write_frame(&mut wire, &frame).await;
                }
                read = read_frame(&mut wire) => {
                    let Some(frame) = read else { break };
                    write_frame(&mut wire_b, &frame).await;
                }
            }
        }
    });
    let hello = Hello::ours();
    let (opener, joiner) = (key(1), key(2));
    let open = accept_noise(a, Purpose::Pair, &WINDOW, &opener, &hello);
    let join = connect_noise(b, Purpose::Pair, &WINDOW, &joiner, &hello);
    let (open, join) = tokio::join!(open, join);
    let (mut opener, _) = open.unwrap();
    let (mut joiner, _) = join.unwrap();

    let (sent, received) = tokio::join!(joiner.send(b"hello"), opener.recv());
    sent.unwrap();
    assert!(matches!(received, Err(ChannelError::Tampered)));
    relay.abort();
}

async fn read_frame(stream: &mut Pipe) -> Option<Vec<u8>> {
    let len = stream.read_u16().await.ok()?;
    let mut frame = vec![0; usize::from(len)];
    stream.read_exact(&mut frame).await.ok()?;
    Some(frame)
}

async fn write_frame(stream: &mut Pipe, frame: &[u8]) {
    stream
        .write_u16(u16::try_from(frame.len()).unwrap())
        .await
        .unwrap();
    stream.write_all(frame).await.unwrap();
}

const CODE: &str = "12345678";
const QR_SECRET: [u8; 16] = [9; 16];

fn opener_check() -> CodeCheck<'static> {
    CodeCheck::Opener {
        secret: &QR_SECRET,
        code: CODE,
    }
}

#[tokio::test]
async fn the_same_code_on_both_sides_is_confirmed_and_both_see_the_same_check_code() {
    let ((mut opener, _), (mut joiner, _)) = connected().await;
    let typed = Secret::PairCode(Zeroizing::new(CODE.to_owned()));

    let (o, j) = tokio::join!(
        confirm_code(&mut opener, opener_check()),
        confirm_code(&mut joiner, CodeCheck::Joiner(&typed))
    );
    let (o, j) = (o.unwrap(), j.unwrap());

    assert_eq!(o, j);
    assert_eq!(o.sas.len(), 6);
    assert!(o.sas.chars().all(|c| c.is_ascii_digit()));
    assert_eq!(format!("{o:?}"), "Confirmed(…)");
    assert_eq!(format!("{typed:?}"), "Secret(…)");
}

#[tokio::test]
async fn a_wrong_code_is_reported_to_both_sides_as_a_wrong_code() {
    let ((mut opener, _), (mut joiner, _)) = connected().await;
    let typed = Secret::PairCode(Zeroizing::new("12345679".to_owned()));

    let (o, j) = tokio::join!(
        confirm_code(&mut opener, opener_check()),
        confirm_code(&mut joiner, CodeCheck::Joiner(&typed))
    );

    assert_eq!(o.err(), Some(CodeError::Wrong));
    assert_eq!(j.err(), Some(CodeError::Wrong));
}

#[tokio::test]
async fn the_secret_from_the_qr_code_works_like_the_typed_code_but_not_in_its_place() {
    let ((mut opener, _), (mut joiner, _)) = connected().await;
    let scanned = Secret::PairSecret(Zeroizing::new(QR_SECRET));
    let (o, j) = tokio::join!(
        confirm_code(&mut opener, opener_check()),
        confirm_code(&mut joiner, CodeCheck::Joiner(&scanned))
    );
    assert!(o.is_ok() && j.is_ok());

    // The secret's bytes typed as a code are another password.
    let ((mut opener, _), (mut joiner, _)) = connected().await;
    let confused = Secret::PairCode(Zeroizing::new(String::from_utf8(vec![9; 16]).unwrap()));
    let (o, j) = tokio::join!(
        confirm_code(&mut opener, opener_check()),
        confirm_code(&mut joiner, CodeCheck::Joiner(&confused))
    );
    assert_eq!(o.err(), Some(CodeError::Wrong));
    assert_eq!(j.err(), Some(CodeError::Wrong));
}

#[tokio::test]
async fn a_relay_between_two_channels_cannot_pass_the_code_check() {
    // The attacker runs one Noise channel with each side and forwards the code-check messages unchanged.
    let ((mut opener, _), (mut to_opener, _)) = connected().await;
    let ((mut from_joiner, _), (mut joiner, _)) = connected().await;
    let code = Secret::PairCode(Zeroizing::new(CODE.to_owned()));
    let relay = async {
        let first = from_joiner.recv().await.unwrap();
        to_opener.send(&first).await.unwrap();
        let reply = to_opener.recv().await.unwrap();
        from_joiner.send(&reply).await.unwrap();
        if let Ok(confirm) = from_joiner.recv().await {
            let _ = to_opener.send(&confirm).await;
        }
        if let Ok(answer) = to_opener.recv().await {
            let _ = from_joiner.send(&answer).await;
        }
    };

    let (o, j, ()) = tokio::join!(
        confirm_code(&mut opener, opener_check()),
        confirm_code(&mut joiner, CodeCheck::Joiner(&code)),
        relay
    );

    assert_eq!(o.err(), Some(CodeError::Wrong));
    assert!(j.is_err());
}

#[tokio::test]
async fn a_peer_that_skips_the_code_check_is_refused() {
    let ((mut opener, _), (mut joiner, _)) = connected().await;
    let bogus = super::message::Message::Confirm { mac: [0; 32] };

    let bytes = bogus.encode();
    let (o, sent) = tokio::join!(
        confirm_code(&mut opener, opener_check()),
        joiner.send(&bytes)
    );

    sent.unwrap();
    assert_eq!(o.err(), Some(CodeError::Broken));
}

#[test]
fn the_versions_both_support_decide_the_protocol() {
    assert_eq!(common_version(&[1, 2], &[1]), Some(1));
    assert_eq!(common_version(&[1, 3, 2], &[2, 3]), Some(3));
    assert_eq!(common_version(&[2], &[1]), None);
    let newer = Hello {
        versions: vec![PROTOCOL_VERSION, PROTOCOL_VERSION + 1],
    };
    assert_eq!(Hello::ours().common_version(&newer), Some(PROTOCOL_VERSION));
}

#[test]
fn malformed_handshake_payloads_are_refused() {
    let encode = |value: &ciborium::Value| {
        let mut bytes = Vec::new();
        ciborium::ser::into_writer(value, &mut bytes).unwrap();
        bytes
    };
    let int = |n: u64| ciborium::Value::Integer(n.into());
    let with = |list: Vec<ciborium::Value>| {
        encode(&ciborium::Value::Map(vec![(
            int(1),
            ciborium::Value::Array(list),
        )]))
    };

    assert_eq!(Hello::decode(&Hello::ours().encode()), Ok(Hello::ours()));
    assert_eq!(Hello::decode(b"\x01"), Err(HelloError));
    assert_eq!(Hello::decode(&with(vec![])), Err(HelloError));
    assert_eq!(Hello::decode(&with(vec![int(1); 17])), Err(HelloError));
    assert_eq!(Hello::decode(&with(vec![int(1 << 40)])), Err(HelloError));
    assert_eq!(
        Hello::decode(&encode(&ciborium::Value::Map(vec![]))),
        Err(HelloError)
    );
}

#[tokio::test]
async fn a_busy_window_says_so_before_any_handshake() {
    let (a, b) = duplex(1 << 16);

    let (probe, hello) = (key(2), Hello::ours());
    let (refusal, outcome) = tokio::join!(
        refuse_busy(a),
        connect_noise(b, Purpose::Pair, &WINDOW, &probe, &hello)
    );

    refusal.unwrap();
    assert!(matches!(outcome, Err(ChannelError::Busy)));
}

#[tokio::test]
async fn a_silent_peer_times_out_when_an_idle_limit_is_set() {
    let ((mut opener, _), (_joiner, _)) = connected().await;
    opener.set_idle_timeout(Some(std::time::Duration::from_millis(50)));

    assert!(matches!(opener.recv().await, Err(ChannelError::TimedOut)));
}

fn introduction(identity: &Identity, role: Role, hash: &[u8; 32]) -> Introduction {
    Introduction {
        device: identity.device_id(),
        dx_public: identity.dx_public(),
        dx_cert: Some(identity.dx_cert()),
        platform: Platform::Linux,
        name: "Demo-PC".to_owned(),
        proof: identity.sign(&proof_message(role, hash, &identity.dx_public())),
    }
}

#[test]
fn an_introduction_proves_the_device_on_this_channel_in_this_role() {
    let identity = Identity::from_seeds(&[1; 32], &[2; 32], &[3; 16]);
    let hash = [5; 32];
    let intro = introduction(&identity, Role::Opener, &hash);

    assert!(intro.is_proved(Role::Opener, &hash));
    assert!(!intro.is_proved(Role::Joiner, &hash), "not reflectable");
    assert!(
        !intro.is_proved(Role::Opener, &[6; 32]),
        "bound to the channel"
    );
    let swapped = Introduction {
        dx_public: [7; 32],
        ..intro.clone()
    };
    assert!(!swapped.is_proved(Role::Opener, &hash), "bound to the key");
    assert_eq!(
        Introduction::from_value(&intro.to_value()),
        Ok(intro.clone())
    );
    let without_cert = Introduction {
        dx_cert: None,
        ..intro.clone()
    };
    assert_eq!(
        Introduction::from_value(&without_cert.to_value()),
        Ok(without_cert)
    );
    let badly_named = Introduction {
        name: " Demo".to_owned(),
        ..intro
    };
    assert!(Introduction::from_value(&badly_named.to_value()).is_err());
    assert!(Introduction::from_value(&ciborium::Value::Integer(1.into())).is_err());
}

#[test]
fn deeply_nested_or_oversized_values_before_the_code_check_are_refused() {
    let mut nested = vec![0x81u8; 200];
    nested.push(0x00);
    let mut bytes = Vec::new();
    let padded = ciborium::Value::Map(vec![
        (
            ciborium::Value::Integer(1.into()),
            ciborium::Value::Array(vec![ciborium::Value::Integer(1.into())]),
        ),
        (
            ciborium::Value::Integer(2.into()),
            ciborium::Value::Bytes(vec![0; 2_000]),
        ),
    ]);
    ciborium::ser::into_writer(&padded, &mut bytes).unwrap();

    assert_eq!(Hello::decode(&nested), Err(HelloError));
    assert_eq!(Hello::decode(&bytes), Err(HelloError), "too large");
    assert_eq!(super::message::Message::decode(&nested), None);
}

#[tokio::test]
async fn a_message_longer_than_asked_for_is_refused() {
    let ((mut opener, _), (mut joiner, _)) = connected().await;

    opener.send(&[7; 2_000]).await.unwrap();

    assert!(matches!(
        joiner.recv_at_most(1_024).await,
        Err(ChannelError::TooLarge)
    ));
}
