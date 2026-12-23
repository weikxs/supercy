//! Whole pairings over TCP on loopback, with short timers.

use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use x25519_dalek::StaticSecret;
use zeroize::Zeroizing;

use super::pair_join::{JoinPairOutcome, Joiner, PairTarget, join_pair};
use super::pair_open::{OpenerEvent, OpenerHost, PairOpener, PairOutcome, run_pair_window};
use crate::channel::code::{CodeCheck, CodeError, Secret, confirm_code};
use crate::channel::hello::Hello;
use crate::channel::message::ErrorCode;
use crate::channel::noise::{Purpose, connect_noise};
use crate::discovery::{Discovery, WindowDirectory};
use crate::group::Group;
use crate::identity::NewDevice;
use crate::lan::announce::Announcement;
use crate::membership::{
    MAX_GROUP_MEMBERS, MemberKind, Newcomer, Platform, sign_event, verify_event,
};
use crate::transport::{Acceptor, Route};
use crate::window::{CloseReason, Timers};

const MINUTE_MS: u64 = 60_000;

pub(super) fn quick() -> Timers {
    Timers {
        handshake_ms: 2_000,
        pair_confirm_ms: 2_000,
        data_idle_ms: 2_000,
        session_max_ms: 10_000,
        keepalive_ms: 100,
    }
}

/// Groups handed to a listener.
type Stored = Arc<Mutex<Vec<Group>>>;
/// What the opener's person was told, other than check codes.
type Told = Arc<Mutex<Vec<String>>>;

/// An open pairing window on device "Demo-Mac".
pub(super) struct Opened {
    pub(super) group: Group,
    pub(super) dx_public: [u8; 32],
    pub(super) fingerprint: String,
    pub(super) code: String,
    pub(super) secret: [u8; 16],
    pub(super) random: [u8; 16],
    pub(super) task: JoinHandle<PairOutcome>,
    pub(super) stored: Stored,
    pub(super) told: Told,
}

/// Opens a window for `group` (founded by `founder`) on `acceptor`; the person answers the check code with
/// `confirm`, or never when `None`.
pub(super) fn open_with(
    group: Group,
    founder: crate::identity::Identity,
    acceptor: Acceptor,
    confirm: Option<bool>,
    wait_ms: u64,
) -> Opened {
    let dx_public = founder.dx_public();
    let opener = PairOpener::new(founder, "Demo-Mac", wait_ms, quick()).unwrap();
    let (events, mut asks) = mpsc::channel(4);
    let told: Told = Arc::default();
    let heard = Arc::clone(&told);
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Some(event) = asks.recv().await {
            let OpenerEvent::CheckCode { answer, .. } = event else {
                heard.lock().unwrap().push(format!("{event:?}"));
                continue;
            };
            match confirm {
                Some(decision) => {
                    let _ = answer.send(decision);
                }
                None => held.push(answer),
            }
        }
    });
    let stored: Stored = Arc::default();
    let record = Arc::clone(&stored);
    let current = group.clone();
    let host = OpenerHost {
        group: Arc::new(move || current.clone()),
        wall: Arc::new(|| 2 * MINUTE_MS),
        listener: Arc::new(move |g: &Group| record.lock().unwrap().push(g.clone())),
    };
    let (fingerprint, code) = (opener.short_fingerprint(), opener.code().to_owned());
    let (secret, random) = (*opener.secret(), opener.window_random());
    Opened {
        group,
        dx_public,
        fingerprint,
        code,
        secret,
        random,
        task: tokio::spawn(run_pair_window(opener, acceptor, host, events)),
        stored,
        told,
    }
}

/// Device "Demo-Mac" founds a group and opens a window on loopback, announced in memory.
async fn open(confirm: Option<bool>, wait_ms: u64) -> (Opened, u16) {
    let (group, founder) = Group::found(Platform::MacOs, "Demo-Mac", MINUTE_MS).unwrap();
    open_group(group, founder, confirm, wait_ms).await
}

async fn open_group(
    group: Group,
    founder: crate::identity::Identity,
    confirm: Option<bool>,
    wait_ms: u64,
) -> (Opened, u16) {
    let discovery = Discovery::Memory(WindowDirectory::default());
    let announcement = Announcement {
        remaining_s: 60,
        window_random: [0; 16],
    };
    let window = discovery.open(&announcement, &[]).await.unwrap();
    let port = window.port;
    (
        open_with(group, founder, window.acceptor, confirm, wait_ms),
        port,
    )
}

pub(super) fn lan(port: u16) -> Route {
    Route::Lan {
        addrs: vec![(IpAddr::from([127, 0, 0, 1]), None)],
        port,
    }
}

pub(super) fn target(route: Route, opened: &Opened, secret: Secret) -> PairTarget {
    PairTarget {
        route,
        fallbacks: Vec::new(),
        window_random: opened.random,
        short_fingerprint: Some(opened.fingerprint.clone()),
        secret,
    }
}

pub(super) fn scanned(opened: &Opened) -> Secret {
    Secret::PairSecret(Zeroizing::new(opened.secret))
}

pub(super) async fn join(target: &PairTarget, decision: bool) -> (JoinPairOutcome, Stored) {
    let joiner = Joiner {
        name: "Demo-Phone".to_owned(),
        platform: Platform::Linux,
        timers: quick(),
    };
    let stored: Stored = Arc::default();
    let record = Arc::clone(&stored);
    let listener = move |g: &Group| record.lock().unwrap().push(g.clone());
    let outcome = join_pair(
        target,
        &joiner,
        || 2 * MINUTE_MS,
        |_, _, _| async move { decision },
        &listener,
    )
    .await;
    (outcome, stored)
}

#[tokio::test]
async fn scanning_the_qr_code_adds_the_device_on_both_sides() {
    let (opened, port) = open(Some(true), 60_000).await;

    let (joined, phone_stored) = join(&target(lan(port), &opened, scanned(&opened)), true).await;
    let outcome = opened.task.await.unwrap();

    let JoinPairOutcome::Paired {
        peer: mac,
        identity,
        group: on_phone,
    } = joined
    else {
        panic!("joiner: {joined:?}");
    };
    let PairOutcome::Paired {
        peer: phone,
        group: on_mac,
    } = outcome
    else {
        panic!("opener: {outcome:?}");
    };
    assert_eq!(phone.device, identity.device_id());
    assert_eq!(phone.name, "Demo-Phone");
    assert_eq!(mac.device, opened.group.founder());
    assert_eq!(mac.name, "Demo-Mac");
    let members = on_mac.members();
    assert_eq!(members.members.len(), 2);
    assert_eq!(
        members.members[&phone.device].name.as_deref(),
        Some("Demo-Phone")
    );
    assert_eq!(
        members.members[&phone.device].dx_public,
        identity.dx_public()
    );
    assert_eq!(on_phone.members(), members);
    assert_eq!(members.members[&phone.device].added_by, mac.device);
    let phone_join = on_mac
        .events()
        .iter()
        .find(|e| matches!(&e.kind, MemberKind::Join { device, .. } if *device == phone.device))
        .unwrap();
    assert!(
        verify_event(on_mac.group_id(), phone_join),
        "the join carries the phone's consent naming the Mac"
    );
    let resigned = sign_event(
        &identity,
        on_mac.group_id(),
        phone_join.kind.clone(),
        phone_join.stamp,
    );
    assert!(
        !verify_event(on_mac.group_id(), &resigned),
        "nobody else can sign the phone's join"
    );
    assert_eq!(on_phone.tag_key(), opened.group.tag_key());
    assert_eq!(phone_stored.lock().unwrap().as_slice(), &[*on_phone]);
    assert_eq!(opened.stored.lock().unwrap().as_slice(), &[*on_mac]);
}

#[tokio::test]
async fn the_typed_code_works_too() {
    let (opened, port) = open(Some(true), 60_000).await;
    let typed = Secret::PairCode(Zeroizing::new(opened.code.clone()));

    let (joined, _) = join(&target(lan(port), &opened, typed), true).await;

    assert!(
        matches!(joined, JoinPairOutcome::Paired { .. }),
        "{joined:?}"
    );
    assert!(matches!(
        opened.task.await.unwrap(),
        PairOutcome::Paired { .. }
    ));
}

#[tokio::test]
async fn a_check_code_mismatch_on_either_side_cancels_and_stores_nothing() {
    let (opened, port) = open(Some(true), 60_000).await;
    let (declined, stored) = join(&target(lan(port), &opened, scanned(&opened)), false).await;
    assert!(
        matches!(declined, JoinPairOutcome::Stopped(ErrorCode::SasMismatch)),
        "{declined:?}"
    );
    assert!(matches!(
        opened.task.await.unwrap(),
        PairOutcome::Stopped(ErrorCode::SasMismatch)
    ));
    assert!(stored.lock().unwrap().is_empty() && opened.stored.lock().unwrap().is_empty());

    let (opened, port) = open(Some(false), 60_000).await;
    let (refused, _) = join(&target(lan(port), &opened, scanned(&opened)), true).await;
    assert!(
        matches!(refused, JoinPairOutcome::Stopped(ErrorCode::SasMismatch)),
        "{refused:?}"
    );
    assert!(matches!(
        opened.task.await.unwrap(),
        PairOutcome::Stopped(ErrorCode::SasMismatch)
    ));
}

#[tokio::test]
async fn three_wrong_codes_close_the_window() {
    let (opened, port) = open(Some(true), 60_000).await;
    for _ in 0..3 {
        let wrong = Secret::PairCode(Zeroizing::new("00000000".to_owned()));
        let (joined, _) = join(&target(lan(port), &opened, wrong), true).await;
        assert!(matches!(joined, JoinPairOutcome::WrongCode), "{joined:?}");
    }

    assert!(matches!(
        opened.task.await.unwrap(),
        PairOutcome::Closed(CloseReason::CodeLocked)
    ));
    // The person hears of each connection and each wrong code (the last one may still be on its way).
    let expected = ["Connected", "WrongCode"].repeat(3);
    for _ in 0..200 {
        if opened.told.lock().unwrap().len() >= expected.len() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(opened.told.lock().unwrap().as_slice(), expected.as_slice());
}

#[tokio::test]
async fn a_connector_with_a_wrong_code_never_learns_the_openers_long_term_key() {
    let (opened, port) = open(Some(true), 60_000).await;
    let link = lan(port).connect(Duration::from_secs(2)).await.unwrap();
    let probe = StaticSecret::from([0x33; 32]);

    let (mut channel, _) =
        connect_noise(link, Purpose::Pair, &opened.random, &probe, &Hello::ours())
            .await
            .unwrap();
    let wrong = Secret::PairCode(Zeroizing::new("00000000".to_owned()));
    let checked = confirm_code(&mut channel, CodeCheck::Joiner(&wrong)).await;

    assert_eq!(checked.err(), Some(CodeError::Wrong));
    assert_ne!(
        channel.remote_static(),
        opened.dx_public,
        "the window has its own key"
    );
    assert!(channel.recv().await.is_err(), "nothing more is sent");
    opened.task.abort();
}

#[tokio::test]
async fn the_device_must_be_the_one_the_person_chose() {
    let (opened, port) = open(Some(true), 60_000).await;
    let mut other = target(lan(port), &opened, scanned(&opened));
    other.short_fingerprint = Some("0000".to_owned());

    let (joined, _) = join(&other, true).await;

    assert!(
        matches!(joined, JoinPairOutcome::Stopped(ErrorCode::NotInGroup)),
        "{joined:?}"
    );
    assert!(matches!(
        opened.task.await.unwrap(),
        PairOutcome::Stopped(ErrorCode::NotInGroup)
    ));
}

#[tokio::test]
async fn a_full_group_adds_nobody() {
    let (mut group, founder) = Group::found(Platform::MacOs, "Demo-Mac", MINUTE_MS).unwrap();
    for n in 1..MAX_GROUP_MEMBERS {
        let id = NewDevice::generate()
            .unwrap()
            .into_identity(group.group_id());
        let at = MINUTE_MS + u64::try_from(n).unwrap();
        let newcomer = Newcomer::consenting(
            &id,
            group.group_id(),
            founder.device_id(),
            [0; 32],
            Platform::Linux,
        );
        group = group.admit(&founder, &newcomer, at).unwrap();
    }
    let (opened, port) = open_group(group, founder, Some(true), 60_000).await;

    let (joined, _) = join(&target(lan(port), &opened, scanned(&opened)), true).await;

    assert!(
        matches!(joined, JoinPairOutcome::Stopped(ErrorCode::GroupFull)),
        "{joined:?}"
    );
    assert!(matches!(
        opened.task.await.unwrap(),
        PairOutcome::Stopped(ErrorCode::GroupFull)
    ));
}

#[tokio::test]
async fn a_second_device_is_told_the_window_is_busy_during_a_handshake() {
    let (opened, port) = open(None, 60_000).await;
    // A connection that never finishes its handshake occupies the window.
    let _stalled = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(150)).await;

    let (second, _) = join(&target(lan(port), &opened, scanned(&opened)), true).await;

    assert!(matches!(second, JoinPairOutcome::Busy), "{second:?}");
    let warned = tokio::time::timeout(Duration::from_secs(5), async {
        while !opened.told.lock().unwrap().iter().any(|e| e == "Refused") {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(warned.is_ok(), "the opener was told of the refused device");
    opened.task.abort();
}

#[tokio::test]
async fn once_a_code_is_verified_the_window_stops_listening() {
    let (opened, port) = open(None, 60_000).await;
    let first_target = target(lan(port), &opened, scanned(&opened));
    let first = tokio::spawn(async move { join(&first_target, true).await });

    assert!(
        crate::transport::tests::refused_within(&lan(port), Duration::from_secs(20)).await,
        "the window kept listening after the code was verified"
    );
    let (second, _) = join(&target(lan(port), &opened, scanned(&opened)), true).await;

    assert!(matches!(second, JoinPairOutcome::Unreachable), "{second:?}");
    first.abort();
    opened.task.abort();
}

#[tokio::test]
async fn an_unused_window_expires() {
    let (opened, _) = open(Some(true), 300).await;

    assert!(matches!(
        opened.task.await.unwrap(),
        PairOutcome::Closed(CloseReason::Expired)
    ));
}

#[test]
fn a_target_comes_from_a_qr_code_on_this_network_or_from_a_found_window_and_a_typed_code() {
    use crate::invite::{InviteError, PairInvite};
    use crate::lan::announce::FoundWindow;
    use crate::lan::interfaces::Eligible;

    let local = [Eligible {
        interface: "en0".to_owned(),
        index: 4,
        addr: IpAddr::from([192, 168, 0, 20]),
        prefix: 24,
    }];
    let invite = |addr: [u8; 4]| PairInvite {
        addrs: vec![IpAddr::from(addr)],
        port: 4242,
        short_fingerprint: "7F3A".to_owned(),
        window_random: [1; 16],
        secret: Zeroizing::new([2; 16]),
    };

    let target = PairTarget::from_invite(&invite([192, 168, 0, 30]).encode(), &local).unwrap();
    assert!(matches!(target.route, Route::Lan { port: 4242, .. }));
    assert_eq!(target.secret, Secret::PairSecret(Zeroizing::new([2; 16])));
    assert_eq!(
        PairTarget::from_invite(&invite([10, 0, 0, 5]).encode(), &local).err(),
        Some(InviteError::NotLocal)
    );
    assert_eq!(
        PairTarget::from_invite("hello", &local).err(),
        Some(InviteError::NotAnInvite)
    );

    let found = FoundWindow {
        announcement: Announcement {
            remaining_s: 30,
            window_random: [1; 16],
        },
        route: lan(4242),
        fallbacks: vec![lan(4343)],
    };
    let typed = PairTarget::with_code(&found, "1234 5678");
    assert_eq!(typed.fallbacks.len(), 1, "every route is kept");
    assert_eq!(
        typed.secret,
        Secret::PairCode(Zeroizing::new("12345678".to_owned()))
    );
    assert_eq!(
        typed.short_fingerprint, None,
        "an announcement names no device"
    );
}

#[tokio::test]
async fn the_joiner_tries_every_route_announced_for_the_window() {
    let (opened, port) = open(Some(true), 60_000).await;
    let spoof = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let spoof_port = spoof.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = spoof.accept().await {
            drop(stream);
        }
    });
    let mut first_the_spoof = target(lan(spoof_port), &opened, scanned(&opened));
    first_the_spoof.fallbacks = vec![lan(port)];

    let (joined, _) = join(&first_the_spoof, true).await;

    assert!(
        matches!(joined, JoinPairOutcome::Paired { .. }),
        "{joined:?}"
    );
}

#[tokio::test]
async fn busy_replies_beyond_the_limit_are_closed_at_once() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt, duplex};
    use tokio::sync::Semaphore;

    use super::window_loop::reply_busy;

    let spent = Arc::new(Semaphore::new(0));
    let (ours, mut theirs) = duplex(1024);
    reply_busy(&spent, Box::new(ours));
    let mut rest = Vec::new();
    theirs.read_to_end(&mut rest).await.unwrap();
    assert!(rest.is_empty(), "closed without a reply");

    let free = Arc::new(Semaphore::new(1));
    let (ours, mut theirs) = duplex(1024);
    reply_busy(&free, Box::new(ours));
    theirs.write_u16(32).await.unwrap();
    theirs.write_all(&[0; 32]).await.unwrap();
    assert_eq!(theirs.read_u16().await.unwrap(), 0, "told busy");
}

mod transport;
