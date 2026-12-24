//! The joining side of pairing: a device not in any group connects to a pairing window, proves the code from
//! the QR code or the screen, checks the opener is the device it chose, has its person compare the check
//! code, receives the group, certifies a new identity for it and is added.

use std::future::Future;
use std::time::Duration;

use tokio::time::timeout;
use x25519_dalek::StaticSecret;
use zeroize::Zeroizing;

use super::pair_data::PairData;
use super::{
    LINGER, MembershipListener, PeerInfo, receive_agreed, receive_data, send_data, send_error,
};
use crate::channel::code::{CodeCheck, CodeError, Secret, confirm_code};
use crate::channel::hello::Hello;
use crate::channel::introduction::{Introduction, Role, proof_message};
use crate::channel::message::{ErrorCode, Message};
use crate::channel::noise::{ChannelError, Purpose, SecureChannel, connect_noise};
use crate::group::Group;
use crate::identity::{Identity, NewDevice, full_fingerprint, short_fingerprint, verify_dx_cert};
use crate::invite::{InviteError, PairInvite};
use crate::lan::announce::FoundWindow;
use crate::lan::interfaces::{Eligible, peer_is_on_link};
use crate::membership::{Newcomer, Platform};
use crate::transport::{BoxLink, Route};
use crate::window::Timers;

/// Extra time allowed beyond the opener's own timer, for the network.
const GRACE: Duration = Duration::from_secs(5);

/// Where the window is and what proves the code.
pub struct PairTarget {
    /// How to reach the window.
    pub route: Route,
    /// Other routes announced for the same window, tried in turn when `route` fails.
    pub fallbacks: Vec<Route>,
    /// The window's random value.
    pub window_random: [u8; 16],
    /// The opener's short fingerprint from a scanned QR code, which must match the device that answers. A
    /// window found on the network names no device; there the person compares the full fingerprints.
    pub short_fingerprint: Option<String>,
    /// The secret from the QR code, or the typed code.
    pub secret: Secret,
}

impl PairTarget {
    /// The window a scanned QR code points to, kept to addresses on this device's links.
    ///
    /// # Errors
    ///
    /// Returns [`InviteError`]; [`InviteError::NotLocal`] when no address is on one of this device's links.
    pub fn from_invite(text: &str, local: &[Eligible]) -> Result<Self, InviteError> {
        let invite = PairInvite::parse(text)?;
        let reachable: Vec<_> = invite
            .addrs
            .iter()
            .filter(|addr| local.iter().any(|l| peer_is_on_link(l, **addr, None)))
            .map(|addr| (*addr, None))
            .collect();
        if reachable.is_empty() {
            return Err(InviteError::NotLocal);
        }
        Ok(Self {
            route: Route::Lan {
                addrs: reachable,
                port: invite.port,
            },
            fallbacks: Vec::new(),
            window_random: invite.window_random,
            short_fingerprint: Some(invite.short_fingerprint),
            secret: Secret::PairSecret(invite.secret),
        })
    }

    /// A window found on the network, with the code the person typed (only its digits are kept).
    #[must_use]
    pub fn with_code(window: &FoundWindow, typed: &str) -> Self {
        Self {
            route: window.route.clone(),
            fallbacks: window.fallbacks.clone(),
            window_random: window.announcement.window_random,
            short_fingerprint: None,
            secret: Secret::PairCode(Zeroizing::new(
                typed.chars().filter(char::is_ascii_digit).collect(),
            )),
        }
    }
}

/// This device as it will join.
#[derive(Debug, Clone)]
pub struct Joiner {
    /// Its name.
    pub name: String,
    /// Its platform.
    pub platform: Platform,
    /// The session timers.
    pub timers: Timers,
}

/// How joining ended.
#[derive(Debug)]
pub enum JoinPairOutcome {
    /// Paired: keep `identity` in the keystore and `group`, already handed to the listener.
    Paired {
        /// The device that added this one.
        peer: PeerInfo,
        /// This device's new identity in the group.
        identity: Box<Identity>,
        /// The group.
        group: Box<Group>,
    },
    /// The window is busy with another device (`BUSY`).
    Busy,
    /// The code was wrong (`CODE_WRONG`).
    WrongCode,
    /// The window could not be reached.
    Unreachable,
    /// The session stopped with this code.
    Stopped(ErrorCode),
    /// The connection broke or went silent.
    Lost,
}

/// Joins the pairing window `target` as `joiner`, with a new identity. `decide` shows the opener, the check
/// code and this device's new full fingerprint to the person and returns whether the codes match.
pub async fn join_pair<D: Future<Output = bool>>(
    target: &PairTarget,
    joiner: &Joiner,
    now_ms: impl Fn() -> u64,
    decide: impl FnOnce(PeerInfo, String, String) -> D,
    listener: &dyn MembershipListener,
) -> JoinPairOutcome {
    let Ok(new) = NewDevice::generate() else {
        return JoinPairOutcome::Stopped(ErrorCode::Cancelled);
    };
    let (mut channel, sas) = match connect(target, &joiner.timers).await {
        Ok(connected) => connected,
        Err(outcome) => return outcome,
    };
    let hash = channel.handshake_hash();
    let opener = match introduce(&mut channel, target, joiner, &new, &hash).await {
        Ok(opener) => opener,
        Err(code) => return stop(&mut channel, code).await,
    };
    let peer = PeerInfo::new(opener.device, &opener.name, opener.platform);
    if !decide(peer.clone(), sas, full_fingerprint(new.device_id())).await {
        return stop(&mut channel, ErrorCode::SasMismatch).await;
    }
    if channel.send(&Message::Agreed.encode()).await.is_err() {
        return JoinPairOutcome::Lost;
    }
    let confirm_wait = Duration::from_millis(joiner.timers.pair_confirm_ms) + GRACE;
    match timeout(confirm_wait, receive_agreed(&mut channel)).await {
        Ok(Ok(())) => {}
        Ok(Err(code)) => return JoinPairOutcome::Stopped(code),
        Err(_) => return stop(&mut channel, ErrorCode::Cancelled).await,
    }
    channel.set_idle_timeout(Some(Duration::from_millis(joiner.timers.data_idle_ms)));
    match exchange(&mut channel, &opener, joiner, new, &now_ms).await {
        Ok((identity, group)) => {
            listener.membership_changed(&group);
            channel.close(LINGER).await;
            JoinPairOutcome::Paired {
                peer,
                identity: Box::new(identity),
                group: Box::new(group),
            }
        }
        Err(code) => stop(&mut channel, code).await,
    }
}

/// Tries the target's route, then each fallback, until one passes the code check. When none does, the most
/// telling failure is returned.
async fn connect(
    target: &PairTarget,
    timers: &Timers,
) -> Result<(SecureChannel<BoxLink>, String), JoinPairOutcome> {
    let mut failure = JoinPairOutcome::Unreachable;
    for route in std::iter::once(&target.route).chain(&target.fallbacks) {
        match connect_route(route, target, timers).await {
            Ok(connected) => return Ok(connected),
            Err(outcome) if telling(&outcome) > telling(&failure) => failure = outcome,
            Err(_) => {}
        }
    }
    Err(failure)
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

/// Connects over `route`, runs the handshake with a key made for this attempt, and checks the code.
async fn connect_route(
    route: &Route,
    target: &PairTarget,
    timers: &Timers,
) -> Result<(SecureChannel<BoxLink>, String), JoinPairOutcome> {
    let handshake = Duration::from_millis(timers.handshake_ms);
    let mut attempt_key = Zeroizing::new([0u8; 32]);
    getrandom::fill(attempt_key.as_mut())
        .map_err(|_| JoinPairOutcome::Stopped(ErrorCode::Cancelled))?;
    let attempt_key = StaticSecret::from(*attempt_key);
    let link = route
        .connect(handshake)
        .await
        .ok_or(JoinPairOutcome::Unreachable)?;
    let window = &target.window_random;
    let connected = timeout(
        handshake,
        connect_noise(link, Purpose::Pair, window, &attempt_key, &Hello::ours()),
    )
    .await;
    let (mut channel, hello) = match connected {
        Ok(Ok(pair)) => pair,
        Ok(Err(ChannelError::Busy)) => return Err(JoinPairOutcome::Busy),
        _ => return Err(JoinPairOutcome::Lost),
    };
    if Hello::ours().common_version(&hello).is_none() {
        return Err(stop(&mut channel, ErrorCode::VersionMismatch).await);
    }
    let check = CodeCheck::Joiner(&target.secret);
    match timeout(handshake, confirm_code(&mut channel, check)).await {
        Ok(Ok(confirmed)) => Ok((channel, confirmed.sas)),
        Ok(Err(CodeError::Wrong)) => Err(JoinPairOutcome::WrongCode),
        Ok(Err(CodeError::Stopped(code))) => Err(JoinPairOutcome::Stopped(code)),
        _ => Err(JoinPairOutcome::Lost),
    }
}

/// Sends this device's introduction and checks the opener's: it signed this channel, it is the device the
/// person chose, and it has a certificate.
async fn introduce(
    channel: &mut SecureChannel<BoxLink>,
    target: &PairTarget,
    joiner: &Joiner,
    new: &NewDevice,
    hash: &[u8; 32],
) -> Result<Introduction, ErrorCode> {
    let dx_public = x25519_dalek::PublicKey::from(new.exchange_secret()).to_bytes();
    let ours = Introduction {
        device: new.device_id(),
        dx_public,
        dx_cert: None,
        platform: joiner.platform,
        name: joiner.name.clone(),
        proof: new.sign(&proof_message(Role::Joiner, hash, &dx_public)),
    };
    send_data(channel, &PairData::Introduce(ours)).await?;
    let PairData::Introduce(opener) = receive_data(channel).await? else {
        return Err(ErrorCode::Protocol);
    };
    let expected = target
        .short_fingerprint
        .as_ref()
        .is_none_or(|chosen| short_fingerprint(opener.device) == *chosen);
    if !opener.is_proved(Role::Opener, hash) || !expected || opener.dx_cert.is_none() {
        return Err(ErrorCode::NotInGroup);
    }
    Ok(opener)
}

/// Receives the group, certifies the new identity for it and consents to be admitted by the opener on this
/// channel, receives the events with this device's join, and sends this device's name.
async fn exchange(
    channel: &mut SecureChannel<BoxLink>,
    opener: &Introduction,
    joiner: &Joiner,
    new: NewDevice,
    now_ms: &impl Fn() -> u64,
) -> Result<(Identity, Group), ErrorCode> {
    let PairData::Group(sent) = receive_data(channel).await? else {
        return Err(ErrorCode::Protocol);
    };
    let group = sent.received(now_ms()).map_err(|_| ErrorCode::Protocol)?;
    if !opener_belongs(&group, opener) {
        return Err(ErrorCode::NotInGroup);
    }
    let identity = new.into_identity(group.group_id());
    let newcomer = Newcomer::consenting(
        &identity,
        group.group_id(),
        opener.device,
        channel.handshake_hash(),
        joiner.platform,
    );
    let credentials = PairData::Credentials {
        cert: newcomer.dx_cert,
        consent: newcomer.consent,
    };
    send_data(channel, &credentials).await?;
    let PairData::Admitted(events) = receive_data(channel).await? else {
        return Err(ErrorCode::Protocol);
    };
    let with_join = group
        .merged(&events, now_ms())
        .map_err(|_| ErrorCode::Protocol)?;
    let added_by_opener = with_join
        .members()
        .members
        .get(&identity.device_id())
        .is_some_and(|member| member.added_by == opener.device);
    if !added_by_opener {
        return Err(ErrorCode::Protocol);
    }
    let named = with_join
        .rename(&identity, &joiner.name, now_ms())
        .map_err(|_| ErrorCode::Protocol)?;
    if let Some(name) = named.events().last() {
        send_data(channel, &PairData::Name(name.clone())).await?;
    }
    Ok((identity, named))
}

/// The opener is a current member of the group it sent, with the key and certificate it introduced.
fn opener_belongs(group: &Group, opener: &Introduction) -> bool {
    let Some(cert) = opener.dx_cert else {
        return false;
    };
    group
        .members()
        .members
        .get(&opener.device)
        .is_some_and(|m| m.dx_public == opener.dx_public)
        && verify_dx_cert(opener.device, group.group_id(), &opener.dx_public, &cert)
}

async fn stop(channel: &mut SecureChannel<BoxLink>, code: ErrorCode) -> JoinPairOutcome {
    send_error(channel, code).await;
    channel.close(LINGER).await;
    JoinPairOutcome::Stopped(code)
}
