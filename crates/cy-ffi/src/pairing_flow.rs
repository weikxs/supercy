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

fn confirm_event(peer: &PeerInfo, check_code: String) -> PairingEvent {
    PairingEvent::ConfirmFingerprint {
        peer_name: peer.name.clone(),
        peer_platform: peer.platform.into(),
        fingerprint: peer.fingerprint.clone(),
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
) {
    while let Some(event) = queue.recv().await {
        let shown = match event {
            OpenerEvent::Connected => PairingEvent::PeerConnected,
            OpenerEvent::WrongCode => PairingEvent::WrongCode,
            OpenerEvent::CheckCode { peer, sas, answer } => {
                *lock(&core.hub.answer) = Some(answer);
                confirm_event(&peer, sas)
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
        match &self.founding {
            Some((identity, founded)) => {
                let identity = crate::sync::copy_identity(identity, founded)?;
                let mut engine = core.engine()?;
                engine.set_up_sync(
                    &core.keystore(),
                    identity,
                    group.clone(),
                    SystemClock.now_ms(),
                )?;
                approve_current(&mut engine, &networks)?;
            }
            None => {
                core.hub.store_group(&core.engine, &group);
                approve_current(&mut *core.engine()?, &networks)?;
            }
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

/// The window to join, or the event that ends the attempt.
async fn target(
    core: &SyncCore,
    input: JoinInput,
    window: Option<&str>,
    observer: &Arc<dyn PairingObserver>,
) -> Result<PairTarget, PairingEvent> {
    let transport = core.hub.transport();
    let discovery = transport.pair;
    match input {
        JoinInput::Qr(text) => {
            let local = discovery
                .addresses()
                .map_err(|_| closed(PairingCloseReason::Unreachable))?;
            PairTarget::from_invite(&text, &local)
                .map_err(|_| closed(PairingCloseReason::Unreachable))
        }
        JoinInput::Code(typed) => {
            let found: Vec<FoundWindow> = discovery
                .browse(transport.browse)
                .await
                .unwrap_or_default()
                .into_iter()
                .filter(|found| {
                    window.is_none_or(|chosen| {
                        found
                            .announcement
                            .short_fingerprint
                            .eq_ignore_ascii_case(chosen)
                    })
                })
                .collect();
            match found.as_slice() {
                [] => Err(closed(PairingCloseReason::Unreachable)),
                [one] => Ok(PairTarget::with_code(one, &typed)),
                several => {
                    let windows = several
                        .iter()
                        .map(|found| PairingWindowInfo {
                            short_fingerprint: found.announcement.short_fingerprint.clone(),
                            remaining_seconds: found.announcement.remaining_s,
                        })
                        .collect();
                    observer.pairing_event(PairingEvent::ChooseWindow { windows });
                    Err(closed(PairingCloseReason::SeveralWindows))
                }
            }
        }
    }
}

async fn join(
    core: &SyncCore,
    name: String,
    input: JoinInput,
    window: Option<&str>,
    observer: &Arc<dyn PairingObserver>,
) -> PairingEvent {
    let target = match target(core, input, window, observer).await {
        Ok(target) => target,
        Err(event) => return event,
    };
    let joiner = Joiner {
        name,
        platform: Platform::current(),
        timers: core.hub.transport().pair_timers,
    };
    let (asking, shell) = (core.clone(), Arc::clone(observer));
    let decide = move |peer: PeerInfo, sas: String| async move {
        let (answer, decision) = oneshot::channel();
        *lock(&asking.hub.answer) = Some(answer);
        shell.pairing_event(confirm_event(&peer, sas));
        decision.await.unwrap_or(false)
    };
    let outcome = join_pair(
        &target,
        &joiner,
        || SystemClock.now_ms(),
        decide,
        &|_: &Group| {},
    )
    .await;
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
    use super::*;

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
