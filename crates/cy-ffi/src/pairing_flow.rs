//! The tasks of a pairing on the runtime: forwarding the opener's events, joining, and setting up
//! sync with the outcome.

use std::sync::Arc;

use cy_link::channel::message::ErrorCode;
use cy_link::lan::announce::FoundWindow;
use cy_link::{
    CloseReason, DeviceId, Group, Identity, JoinPairOutcome, Joiner, OpenerEvent, PairOutcome,
    PairTarget, PeerInfo, Platform, join_pair,
};
use cy_platform::{Clock, SystemClock};
use tokio::sync::{mpsc, oneshot};

use crate::devices::device_info;
use crate::networks::approve_current;
use crate::pairing::JoinInput;
use crate::runtime::lock;
use crate::sync::SyncCore;
use crate::{
    PairingCloseReason, PairingEvent, PairingObserver, PairingWindowInfo, SupercyError, SyncDevice,
};

fn closed(reason: PairingCloseReason) -> PairingEvent {
    PairingEvent::Closed { reason }
}

/// The most windows with one label a join tries.
const MAX_CANDIDATES: usize = 8;

fn confirm_event(peer: &PeerInfo, check_code: String, own_fingerprint: String) -> PairingEvent {
    PairingEvent::ConfirmFingerprint {
        peer_name: peer.name.clone(),
        peer_platform: peer.platform.into(),
        fingerprint: peer.fingerprint.clone(),
        own_fingerprint,
        check_code,
    }
}

pub(crate) fn window_reason(reason: CloseReason) -> PairingCloseReason {
    match reason {
        CloseReason::Expired => PairingCloseReason::Expired,
        CloseReason::CodeLocked => PairingCloseReason::TooManyWrongCodes,
        CloseReason::TooManyConnections => PairingCloseReason::Busy,
        CloseReason::ConfirmTimeout => PairingCloseReason::ConfirmTimeout,
        CloseReason::DataIdle | CloseReason::SessionTimeout => PairingCloseReason::Timeout,
        CloseReason::Done | CloseReason::Cancelled => PairingCloseReason::Cancelled,
    }
}

pub(crate) fn code_reason(code: ErrorCode) -> PairingCloseReason {
    match code {
        ErrorCode::Busy => PairingCloseReason::Busy,
        ErrorCode::CodeWrong => PairingCloseReason::WrongCode,
        ErrorCode::CodeLocked => PairingCloseReason::TooManyWrongCodes,
        ErrorCode::NotInGroup => PairingCloseReason::WrongDevice,
        ErrorCode::Removed => PairingCloseReason::DeviceRemoved,
        ErrorCode::AlreadyMember => PairingCloseReason::AlreadyMember,
        ErrorCode::GroupFull => PairingCloseReason::GroupFull,
        ErrorCode::VersionMismatch => PairingCloseReason::VersionMismatch,
        ErrorCode::SasMismatch => PairingCloseReason::FingerprintMismatch,
        ErrorCode::TooLarge | ErrorCode::Cancelled | ErrorCode::Protocol => {
            PairingCloseReason::Cancelled
        }
    }
}

/// Hands the opener's events to the shell; a check code waits for `confirm_pairing`.
pub(crate) async fn forward_opener_events(
    core: SyncCore,
    mut queue: mpsc::Receiver<OpenerEvent>,
    observer: Arc<dyn PairingObserver>,
    own_fingerprint: String,
) {
    while let Some(event) = queue.recv().await {
        let shown = match event {
            OpenerEvent::Connected => PairingEvent::PeerConnected,
            OpenerEvent::WrongCode => PairingEvent::WrongCode,
            OpenerEvent::Refused => PairingEvent::OtherDeviceRefused,
            OpenerEvent::CheckCode { peer, sas, answer } => {
                *lock(&core.hub.answer) = Some(answer);
                confirm_event(&peer, sas, own_fingerprint.clone())
            }
        };
        observer.pairing_event(shown);
    }
}

/// The opening side once its window closed.
pub(crate) struct OpenerEnd {
    pub(crate) core: SyncCore,
    /// The identity and group founded for this window, when the device was not paired before.
    pub(crate) founding: Option<(Identity, Group)>,
}

impl OpenerEnd {
    /// Stores a pairing; the last event for the shell.
    pub(crate) async fn finish(self, outcome: PairOutcome) -> PairingEvent {
        match outcome {
            PairOutcome::Paired { peer, group } => match self.store(*group, peer.device).await {
                Ok(device) => PairingEvent::Paired { device },
                Err(_) => closed(PairingCloseReason::Failed),
            },
            PairOutcome::Closed(reason) => closed(window_reason(reason)),
            PairOutcome::Stopped(code) => closed(code_reason(code)),
        }
    }

    /// Keeps the group with the new device (setting up sync when this window founded it), approves
    /// the networks this device is on, and hands the join to the running node for the others.
    async fn store(&self, group: Group, peer: DeviceId) -> Result<SyncDevice, SupercyError> {
        let core = &self.core;
        let networks = lock(&core.hub.networks).clone();
        if let Some((identity, founded)) = &self.founding {
            let identity = crate::sync::copy_identity(identity, founded)?;
            let mut engine = core.engine()?;
            engine.set_up_sync(
                &core.keystore(),
                identity,
                group.clone(),
                SystemClock.now_ms(),
            )?;
            approve_current(&mut engine, &networks)?;
        } else {
            core.hub.store_group(&core.engine, &group);
            approve_current(&mut *core.engine()?, &networks)?;
        }
        if let Some(node) = core.hub.node() {
            node.update_group(&group).await;
        }
        core.hub.state_changed(&core.engine);
        let engine = core.engine()?;
        engine
            .sync_group()
            .and_then(|stored| device_info(&engine, stored, &core.hub, peer))
            .ok_or_else(|| SupercyError::Internal {
                message: "the new device is missing from the stored group".into(),
            })
    }
}

/// Joins a window; the last event for the shell.
pub(crate) async fn run_join(
    core: SyncCore,
    name: String,
    input: JoinInput,
    window: Option<String>,
    observer: Arc<dyn PairingObserver>,
) -> PairingEvent {
    join(&core, name, input, window.as_deref(), &observer).await
}

/// The windows to try in turn, or the event that ends the attempt.
async fn targets(
    core: &SyncCore,
    input: JoinInput,
    window: Option<&str>,
    observer: &Arc<dyn PairingObserver>,
) -> Result<Vec<PairTarget>, PairingEvent> {
    let transport = core.hub.transport();
    let discovery = transport.pair;
    // Only the cards the shell reported, as for sync (Windows leaves out public networks).
    let networks = lock(&core.hub.networks).clone();
    match input {
        JoinInput::Qr(text) => {
            let local = discovery
                .addresses(&networks)
                .map_err(|_| closed(PairingCloseReason::Unreachable))?;
            PairTarget::from_invite(&text, &local)
                .map(|target| vec![target])
                .map_err(|_| closed(PairingCloseReason::Unreachable))
        }
        JoinInput::Code(typed) => {
            let found: Vec<FoundWindow> = discovery
                .browse(transport.browse, &networks)
                .await
                .unwrap_or_default();
            match candidates(found, window) {
                Ok(chosen) if chosen.is_empty() => Err(closed(PairingCloseReason::Unreachable)),
                Ok(chosen) => Ok(chosen
                    .iter()
                    .map(|found| PairTarget::with_code(found, &typed))
                    .collect()),
                Err(windows) => {
                    observer.pairing_event(PairingEvent::ChooseWindow { windows });
                    Err(closed(PairingCloseReason::SeveralWindows))
                }
            }
        }
    }
}

/// The windows of `found` to try: those with the `chosen` label, or all when they show a single label (a
/// window and others announced under its label: the code check tells them apart). `Err` lists the labels to
/// choose from when several are shown and none was chosen.
pub(crate) fn candidates(
    found: Vec<FoundWindow>,
    chosen: Option<&str>,
) -> Result<Vec<FoundWindow>, Vec<PairingWindowInfo>> {
    let kept: Vec<FoundWindow> = found
        .into_iter()
        .filter(|f| chosen.is_none_or(|label| f.announcement.label().eq_ignore_ascii_case(label)))
        .take(MAX_CANDIDATES)
        .collect();
    let mut labels: Vec<PairingWindowInfo> = Vec::new();
    for window in &kept {
        let label = window.announcement.label();
        if !labels.iter().any(|known| known.label == label) {
            labels.push(PairingWindowInfo {
                label,
                remaining_seconds: window.announcement.remaining_s,
            });
        }
    }
    if chosen.is_none() && labels.len() > 1 {
        return Err(labels);
    }
    Ok(kept)
}

/// Whether a failed attempt lets the next window with the same label be tried: the window was not the
/// right one, or not there. Once the person was asked, or the right window refused, the join ends.
fn try_next(outcome: &JoinPairOutcome) -> bool {
    match outcome {
        JoinPairOutcome::Busy
        | JoinPairOutcome::WrongCode
        | JoinPairOutcome::Unreachable
        | JoinPairOutcome::Lost => true,
        JoinPairOutcome::Stopped(code) => matches!(
            code,
            ErrorCode::NotInGroup | ErrorCode::Protocol | ErrorCode::VersionMismatch
        ),
        JoinPairOutcome::Paired { .. } => false,
    }
}

/// How much a failure tells the person: a wrong code first, then a busy window, a stop, a lost connection.
fn telling(outcome: &JoinPairOutcome) -> u8 {
    match outcome {
        JoinPairOutcome::WrongCode => 4,
        JoinPairOutcome::Busy => 3,
        JoinPairOutcome::Stopped(_) => 2,
        JoinPairOutcome::Lost => 1,
        JoinPairOutcome::Unreachable | JoinPairOutcome::Paired { .. } => 0,
    }
}

async fn join(
    core: &SyncCore,
    name: String,
    input: JoinInput,
    window: Option<&str>,
    observer: &Arc<dyn PairingObserver>,
) -> PairingEvent {
    let targets = match targets(core, input, window, observer).await {
        Ok(targets) => targets,
        Err(event) => return event,
    };
    let joiner = Joiner {
        name,
        platform: Platform::current(),
        timers: core.hub.transport().pair_timers,
    };
    let mut failure = JoinPairOutcome::Unreachable;
    for target in &targets {
        let outcome = join_one(core, target, &joiner, observer).await;
        if !try_next(&outcome) {
            return shown(core, outcome);
        }
        if telling(&outcome) >= telling(&failure) {
            failure = outcome;
        }
    }
    shown(core, failure)
}

/// One attempt at `target`.
async fn join_one(
    core: &SyncCore,
    target: &PairTarget,
    joiner: &Joiner,
    observer: &Arc<dyn PairingObserver>,
) -> JoinPairOutcome {
    let (asking, shell) = (core.clone(), Arc::clone(observer));
    let decide = move |peer: PeerInfo, sas: String, own: String| async move {
        let (answer, decision) = oneshot::channel();
        *lock(&asking.hub.answer) = Some(answer);
        shell.pairing_event(confirm_event(&peer, sas, own));
        decision.await.unwrap_or(false)
    };
    join_pair(
        target,
        joiner,
        || SystemClock.now_ms(),
        decide,
        &|_: &Group| {},
    )
    .await
}

/// The event for how joining ended, setting up sync when it paired.
fn shown(core: &SyncCore, outcome: JoinPairOutcome) -> PairingEvent {
    match outcome {
        JoinPairOutcome::Paired {
            peer,
            identity,
            group,
        } => match set_up_joined(core, *identity, *group, peer.device) {
            Ok(device) => PairingEvent::Paired { device },
            Err(_) => closed(PairingCloseReason::Failed),
        },
        JoinPairOutcome::Busy => closed(PairingCloseReason::Busy),
        JoinPairOutcome::WrongCode => closed(PairingCloseReason::WrongCode),
        JoinPairOutcome::Unreachable => closed(PairingCloseReason::Unreachable),
        JoinPairOutcome::Stopped(stop) => closed(code_reason(stop)),
        JoinPairOutcome::Lost => closed(PairingCloseReason::Cancelled),
    }
}

/// Sets up sync with the identity and group the opener gave, and approves this device's networks.
fn set_up_joined(
    core: &SyncCore,
    identity: Identity,
    group: Group,
    opener: DeviceId,
) -> Result<SyncDevice, SupercyError> {
    let networks = lock(&core.hub.networks).clone();
    let device = {
        let mut engine = core.engine()?;
        engine.set_up_sync(&core.keystore(), identity, group, SystemClock.now_ms())?;
        approve_current(&mut engine, &networks)?;
        engine
            .sync_group()
            .and_then(|stored| device_info(&engine, stored, &core.hub, opener))
    };
    core.hub.state_changed(&core.engine);
    device.ok_or_else(|| SupercyError::Internal {
        message: "the device that added this one is missing from the group".into(),
    })
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;

    use cy_link::lan::announce::{Announcement, window_label};
    use cy_link::transport::Route;

    use super::*;

    fn window(random: u8, last: u8) -> FoundWindow {
        FoundWindow {
            announcement: Announcement {
                remaining_s: 60,
                window_random: [random; 16],
            },
            route: Route::Lan {
                addrs: vec![(IpAddr::from([192, 168, 1, last]), None)],
                port: 4000,
            },
            fallbacks: Vec::new(),
        }
    }

    fn routes(windows: &[FoundWindow]) -> Vec<IpAddr> {
        windows
            .iter()
            .filter_map(|w| match &w.route {
                Route::Lan { addrs, .. } => addrs.first().map(|(addr, _)| *addr),
                Route::Direct { .. } => None,
            })
            .collect()
    }

    #[test]
    fn a_window_is_chosen_by_the_label_its_opener_shows() {
        let (real, other) = (window(1, 20), window(2, 30));
        let label = window_label(&[1; 16]);
        assert_ne!(label, window_label(&[2; 16]));

        let several = candidates(vec![real.clone(), other.clone()], None).unwrap_err();
        assert_eq!(several.len(), 2);
        assert!(several.iter().any(|w| w.label == label));

        let chosen = candidates(vec![other, real.clone()], Some(&label.to_lowercase())).unwrap();
        assert_eq!(routes(&chosen), routes(&[real]));
    }

    #[test]
    fn a_spoof_under_the_same_label_does_not_hide_the_real_window() {
        // The spoof copies the real window's random value, so it shows the same label: both are tried.
        let (spoof, real) = (window(1, 66), window(1, 20));

        let tried = candidates(vec![spoof.clone(), real.clone()], None).unwrap();
        assert_eq!(routes(&tried), routes(&[spoof, real]));

        let flood: Vec<FoundWindow> = (0..20).map(|n| window(1, n)).collect();
        assert_eq!(candidates(flood, None).unwrap().len(), MAX_CANDIDATES);
        assert!(candidates(Vec::new(), None).unwrap().is_empty());
    }

    #[test]
    fn only_failures_that_point_elsewhere_try_the_next_window() {
        for next in [
            JoinPairOutcome::Busy,
            JoinPairOutcome::WrongCode,
            JoinPairOutcome::Unreachable,
            JoinPairOutcome::Lost,
            JoinPairOutcome::Stopped(ErrorCode::NotInGroup),
        ] {
            assert!(try_next(&next), "{next:?}");
        }
        for last in [
            JoinPairOutcome::Stopped(ErrorCode::SasMismatch),
            JoinPairOutcome::Stopped(ErrorCode::AlreadyMember),
            JoinPairOutcome::Stopped(ErrorCode::Removed),
        ] {
            assert!(!try_next(&last), "{last:?}");
        }
        assert!(telling(&JoinPairOutcome::WrongCode) > telling(&JoinPairOutcome::Unreachable));
    }

    #[test]
    fn every_close_reason_and_code_has_a_reason_for_the_shell() {
        let reasons = [
            (CloseReason::Expired, PairingCloseReason::Expired),
            (
                CloseReason::CodeLocked,
                PairingCloseReason::TooManyWrongCodes,
            ),
            (CloseReason::TooManyConnections, PairingCloseReason::Busy),
            (
                CloseReason::ConfirmTimeout,
                PairingCloseReason::ConfirmTimeout,
            ),
            (CloseReason::DataIdle, PairingCloseReason::Timeout),
            (CloseReason::SessionTimeout, PairingCloseReason::Timeout),
            (CloseReason::Done, PairingCloseReason::Cancelled),
            (CloseReason::Cancelled, PairingCloseReason::Cancelled),
        ];
        for (reason, shown) in reasons {
            assert_eq!(window_reason(reason), shown);
        }
        let codes = [
            (ErrorCode::Busy, PairingCloseReason::Busy),
            (ErrorCode::CodeWrong, PairingCloseReason::WrongCode),
            (ErrorCode::CodeLocked, PairingCloseReason::TooManyWrongCodes),
            (ErrorCode::NotInGroup, PairingCloseReason::WrongDevice),
            (ErrorCode::Removed, PairingCloseReason::DeviceRemoved),
            (ErrorCode::AlreadyMember, PairingCloseReason::AlreadyMember),
            (ErrorCode::GroupFull, PairingCloseReason::GroupFull),
            (
                ErrorCode::VersionMismatch,
                PairingCloseReason::VersionMismatch,
            ),
            (
                ErrorCode::SasMismatch,
                PairingCloseReason::FingerprintMismatch,
            ),
            (ErrorCode::TooLarge, PairingCloseReason::Cancelled),
            (ErrorCode::Cancelled, PairingCloseReason::Cancelled),
            (ErrorCode::Protocol, PairingCloseReason::Cancelled),
        ];
        for (code, shown) in codes {
            assert_eq!(code_reason(code), shown);
        }
    }
}
