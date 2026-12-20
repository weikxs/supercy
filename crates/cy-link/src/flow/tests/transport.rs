//! One window across transports: a real loopback listener and an in-memory direct transport.

use std::sync::Arc;
use std::time::Duration;

use super::{lan, open_with, scanned, target};
use crate::flow::pair_join::JoinPairOutcome;
use crate::flow::pair_open::PairOutcome;
use crate::group::Group;
use crate::identity::short_fingerprint;
use crate::lan::interfaces::Eligible;
use crate::lan::listen::Listeners;
use crate::membership::Platform;
use crate::transport::tests::FakeLink;
use crate::transport::{Acceptor, Route, Via};

/// Opens a window on loopback and on an in-memory link; the check code is confirmed when `confirm`.
async fn open_both(confirm: Option<bool>) -> (Route, Route, super::Opened) {
    let loopback = Eligible {
        interface: "lo".to_owned(),
        index: 1,
        addr: std::net::IpAddr::from([127, 0, 0, 1]),
        prefix: 8,
    };
    let listeners = Listeners::bind(&[loopback]).await.unwrap();
    let port = listeners.port();
    let mut acceptor = Acceptor::new();
    acceptor.add_lan(listeners);
    let direct = Route::Direct {
        via: Via::Direct,
        connector: Arc::new(FakeLink(acceptor.sender())),
    };
    let (group, founder) = Group::found(Platform::Windows, "Demo-PC", 60_000).unwrap();
    assert!(!short_fingerprint(founder.device_id()).is_empty());
    let opened = open_with(group, founder, acceptor, confirm, 60_000);
    (lan(port), direct, opened)
}

#[tokio::test]
async fn a_pairing_runs_the_same_over_a_direct_transport() {
    let (_, direct, opened) = open_both(Some(true)).await;

    let (joined, _) = super::join(&target(direct, &opened, scanned(&opened)), true).await;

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
async fn one_connection_at_a_time_across_transports() {
    let (lan, direct, opened) = open_both(None).await;
    // A local-network connection that never finishes its handshake occupies the window.
    let _stalled = lan.connect(Duration::from_secs(1)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(150)).await;

    let (joined, _) = super::join(&target(direct, &opened, scanned(&opened)), true).await;

    assert!(matches!(joined, JoinPairOutcome::Busy), "{joined:?}");
    opened.task.abort();
}
