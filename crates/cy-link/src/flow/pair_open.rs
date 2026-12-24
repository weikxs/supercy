//! The opener's side of a pairing window.
//!
//! The opener is already in a group (the layer above founds one with [`Group::found`] before the first
//! pairing). Each connection goes through the handshake with the window's own static key, the pairing code
//! (the QR code's secret or the typed code), the introductions, the check code both people compare, and the
//! group exchange. Nothing about the group is sent before both people agree.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};
use tokio::time::interval;
use x25519_dalek::StaticSecret;
use zeroize::Zeroizing;

use super::pair_data::PairData;
use super::window_loop::{Progress, run_window};
use super::{LINGER, PeerInfo, receive_agreed, receive_data, send_data, send_error};
use crate::channel::code::{CodeCheck, CodeError, confirm_code_counting};
use crate::channel::hello::Hello;
use crate::channel::introduction::{Introduction, Role, proof_message};
use crate::channel::message::{ErrorCode, Message};
use crate::channel::noise::{Purpose, SecureChannel, accept_noise};
use crate::group::{Group, GroupError};
use crate::identity::{Identity, IdentityError, short_fingerprint};
use crate::invite::{PAIR_CODE_DIGITS, new_code, new_random};
use crate::membership::{MemberKind, Newcomer, Platform};
use crate::transport::{Acceptor, BoxLink};
use crate::window::{CloseReason, Timers};

/// Reads the group as it is now; called when a connection needs it.
pub type CurrentGroup = Arc<dyn Fn() -> Group + Send + Sync>;
/// The wall clock in Unix milliseconds.
pub type WallClock = Arc<dyn Fn() -> u64 + Send + Sync>;

/// What the opener's person is told and asked.
#[derive(Debug)]
pub enum OpenerEvent {
    /// A device connected and finished the handshake; it is about to prove the code.
    Connected,
    /// A device proved a wrong code; the window counts it.
    WrongCode,
    /// The code was right: the person compares the check code with the other screen and confirms (`true`) or
    /// reports a mismatch. No answer within the confirmation time cancels.
    CheckCode {
        /// The device being added.
        peer: PeerInfo,
        /// The six-digit check code.
        sas: String,
        /// The answer.
        answer: oneshot::Sender<bool>,
    },
    /// Another device tried to connect while the window was busy with one and was turned away; the person
    /// may want to cancel if they expected no one else.
    Refused,
}

/// How a pairing window ended.
#[derive(Debug)]
pub enum PairOutcome {
    /// Paired: `group` is the new group, to keep.
    Paired {
        /// The new device.
        peer: PeerInfo,
        /// The group with the new device.
        group: Box<Group>,
    },
    /// The window closed without pairing.
    Closed(CloseReason),
    /// The session stopped with this code.
    Stopped(ErrorCode),
}

/// One pairing window on the opening device: its codes and its keys. The codes and the static key are made
/// for this window only.
pub struct PairOpener {
    identity: Identity,
    name: String,
    platform: Platform,
    code: Zeroizing<String>,
    secret: Zeroizing<[u8; 16]>,
    window_random: [u8; 16],
    window_key: StaticSecret,
    wait_ms: u64,
    timers: Timers,
}

impl PairOpener {
    /// A new window for this device, named `name`, that waits `wait_ms` for the right code.
    ///
    /// # Errors
    ///
    /// Returns [`IdentityError::RandomUnavailable`] when the system has no random bytes.
    pub fn new(
        identity: Identity,
        name: &str,
        wait_ms: u64,
        timers: Timers,
    ) -> Result<Self, IdentityError> {
        let random = |_| IdentityError::RandomUnavailable;
        let mut window_key = Zeroizing::new([0u8; 32]);
        getrandom::fill(window_key.as_mut()).map_err(random)?;
        Ok(Self {
            identity,
            name: name.to_owned(),
            platform: Platform::current(),
            code: new_code(PAIR_CODE_DIGITS).map_err(random)?,
            secret: Zeroizing::new(new_random().map_err(random)?),
            window_random: new_random().map_err(random)?,
            window_key: StaticSecret::from(*window_key),
            wait_ms,
            timers,
        })
    }

    /// The 8-digit code to show.
    #[must_use]
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The secret for the QR code.
    #[must_use]
    pub fn secret(&self) -> &[u8; 16] {
        &self.secret
    }

    /// The window's random value, announced and put in the QR code.
    #[must_use]
    pub fn window_random(&self) -> [u8; 16] {
        self.window_random
    }

    /// This device's short fingerprint, announced and put in the QR code.
    #[must_use]
    pub fn short_fingerprint(&self) -> String {
        short_fingerprint(self.identity.device_id())
    }

    fn introduction(&self, handshake_hash: &[u8; 32]) -> Introduction {
        let dx_public = self.identity.dx_public();
        Introduction {
            device: self.identity.device_id(),
            dx_public,
            dx_cert: Some(self.identity.dx_cert()),
            platform: self.platform,
            name: self.name.clone(),
            proof: self
                .identity
                .sign(&proof_message(Role::Opener, handshake_hash, &dx_public)),
        }
    }
}

/// What the window needs from the layer above.
#[derive(Clone)]
pub struct OpenerHost {
    /// The group as it is now.
    pub group: CurrentGroup,
    /// The wall clock.
    pub wall: WallClock,
}

/// Runs a pairing window until it closes. `acceptor` holds the window's transports and announcement; they
/// stop as soon as a code is verified.
pub async fn run_pair_window(
    opener: PairOpener,
    acceptor: Acceptor,
    host: OpenerHost,
    events: mpsc::Sender<OpenerEvent>,
) -> PairOutcome {
    let (wait_ms, timers) = (opener.wait_ms, opener.timers);
    let shared = Arc::new(opener);
    let serve_one = |link: BoxLink, progress: mpsc::Sender<Progress<PairOutcome>>| {
        let connection = Connection {
            opener: Arc::clone(&shared),
            host: host.clone(),
            events: events.clone(),
            progress,
        };
        tokio::spawn(connection.serve(link))
    };
    let refused = |events: &mpsc::Sender<OpenerEvent>| {
        // A full queue drops the warning; the person has been told already.
        let _ = events.try_send(OpenerEvent::Refused);
    };
    run_window(wait_ms, timers, acceptor, serve_one, || refused(&events))
        .await
        .unwrap_or_else(PairOutcome::Closed)
}

/// One connection's task.
struct Connection {
    opener: Arc<PairOpener>,
    host: OpenerHost,
    events: mpsc::Sender<OpenerEvent>,
    progress: mpsc::Sender<Progress<PairOutcome>>,
}

impl Connection {
    async fn report(&self, progress: Progress<PairOutcome>) {
        let _ = self.progress.send(progress).await;
    }

    /// Tells the person; nobody listening is fine.
    async fn tell(&self, event: OpenerEvent) {
        let _ = self.events.send(event).await;
    }

    async fn serve(self, link: BoxLink) {
        let opener = &self.opener;
        let accepted = accept_noise(
            link,
            Purpose::Pair,
            &opener.window_random,
            &opener.window_key,
            &Hello::ours(),
        )
        .await;
        let Ok((mut channel, hello)) = accepted else {
            return self.report(Progress::Dropped).await;
        };
        if Hello::ours().common_version(&hello).is_none() {
            send_error(&mut channel, ErrorCode::VersionMismatch).await;
            return self.report(Progress::Dropped).await;
        }
        self.tell(OpenerEvent::Connected).await;
        let check = CodeCheck::Opener {
            secret: &opener.secret,
            code: &opener.code,
        };
        // The guess is counted as it arrives, before the answer, so no timer can lose it.
        let progress = &self.progress;
        let guess_arrived = || {
            let _ = progress.try_send(Progress::CodeStarted);
        };
        let sas = match confirm_code_counting(&mut channel, check, guess_arrived).await {
            Ok(confirmed) => confirmed.sas,
            Err(CodeError::Wrong) => {
                self.tell(OpenerEvent::WrongCode).await;
                return self.report(Progress::CodeFailed).await;
            }
            Err(_) => return self.report(Progress::Dropped).await,
        };
        self.report(Progress::CodePassed).await;
        let outcome = match self.pair(&mut channel, sas).await {
            Ok((peer, group)) => PairOutcome::Paired {
                peer,
                group: Box::new(group),
            },
            Err(code) => {
                send_error(&mut channel, code).await;
                PairOutcome::Stopped(code)
            }
        };
        channel.close(LINGER).await;
        self.report(Progress::Finished(outcome)).await;
    }

    /// After a right code: introductions, the check code, then the group exchange.
    async fn pair(
        &self,
        channel: &mut SecureChannel<BoxLink>,
        sas: String,
    ) -> Result<(PeerInfo, Group), ErrorCode> {
        let hash = channel.handshake_hash();
        let PairData::Introduce(joiner) = receive_data(channel).await? else {
            return Err(ErrorCode::Protocol);
        };
        if !joiner.is_proved(Role::Joiner, &hash) {
            return Err(ErrorCode::Protocol);
        }
        check_newcomer(&(self.host.group)(), &joiner)?;
        send_data(
            channel,
            &PairData::Introduce(self.opener.introduction(&hash)),
        )
        .await?;
        let peer = PeerInfo::new(joiner.device, &joiner.name, joiner.platform);
        let ask = |answer| OpenerEvent::CheckCode {
            peer: peer.clone(),
            sas,
            answer,
        };
        if !self.ask_person(channel, ask).await {
            return Err(ErrorCode::SasMismatch);
        }
        receive_agreed(channel).await?;
        channel
            .send(&Message::Agreed.encode())
            .await
            .map_err(|_| ErrorCode::Cancelled)?;
        self.report(Progress::Agreed).await;
        channel.set_idle_timeout(Some(Duration::from_millis(self.opener.timers.data_idle_ms)));
        let group = self.exchange(channel, &joiner).await?;
        Ok((peer, group))
    }

    /// Sends the group, admits the joiner with the certificate and the consent it returns (the consent names
    /// this device and is bound to this channel), sends the events back and takes the joiner's signed name.
    async fn exchange(
        &self,
        channel: &mut SecureChannel<BoxLink>,
        joiner: &Introduction,
    ) -> Result<Group, ErrorCode> {
        let group = (self.host.group)();
        send_data(channel, &PairData::Group(group.clone())).await?;
        let PairData::Credentials { cert, consent } = receive_data(channel).await? else {
            return Err(ErrorCode::Protocol);
        };
        self.moved();
        let newcomer = Newcomer {
            device: joiner.device,
            dx_public: joiner.dx_public,
            dx_cert: cert,
            platform: joiner.platform,
            nonce: channel.handshake_hash(),
            consent,
        };
        let wall = (self.host.wall)();
        let admitted = group
            .admit(&self.opener.identity, &newcomer, wall)
            .map_err(group_error)?;
        send_data(channel, &PairData::Admitted(admitted.events().to_vec())).await?;
        // The name is a courtesy: without it the device is still added, and it can rename itself later.
        let named = match receive_data(channel).await {
            Ok(PairData::Name(event)) if is_own_name(&event, joiner) => admitted
                .merged(&[event], (self.host.wall)())
                .unwrap_or_else(|_| admitted.clone()),
            _ => admitted,
        };
        Ok(named)
    }

    /// Tells the window the exchange moved, so its idle timer counts from now. A full report queue drops
    /// it: the window then judges by an earlier move, which only ends the exchange sooner.
    fn moved(&self) {
        let _ = self.progress.try_send(Progress::Activity);
    }

    /// Asks the person to compare the check code, sending keepalives until they answer. The window's timer
    /// ends the task when nobody answers.
    async fn ask_person(
        &self,
        channel: &mut SecureChannel<BoxLink>,
        event: impl FnOnce(oneshot::Sender<bool>) -> OpenerEvent,
    ) -> bool {
        let (answer, mut decision) = oneshot::channel();
        if self.events.send(event(answer)).await.is_err() {
            return false;
        }
        let mut keepalive = interval(Duration::from_millis(self.opener.timers.keepalive_ms));
        keepalive.tick().await;
        loop {
            tokio::select! {
                decided = &mut decision => return decided.unwrap_or(false),
                _ = keepalive.tick() => {
                    if channel.send(&Message::Keepalive.encode()).await.is_err() {
                        return false;
                    }
                }
            }
        }
    }
}

/// The new device must be neither removed nor already in the group, and the group must have room.
fn check_newcomer(group: &Group, joiner: &Introduction) -> Result<(), ErrorCode> {
    let members = group.members();
    if members.is_removed(joiner.device) {
        return Err(ErrorCode::Removed);
    }
    if members.is_member(joiner.device) || members.is_quarantined(joiner.device) {
        return Err(ErrorCode::AlreadyMember);
    }
    if members.is_full() {
        return Err(ErrorCode::GroupFull);
    }
    Ok(())
}

/// Only the joiner's rename of itself is taken from it.
fn is_own_name(event: &crate::membership::MemberEvent, joiner: &Introduction) -> bool {
    event.author == joiner.device
        && matches!(&event.kind, MemberKind::Rename { device, .. } if *device == joiner.device)
}

fn group_error(error: GroupError) -> ErrorCode {
    match error {
        GroupError::Full => ErrorCode::GroupFull,
        GroupError::AlreadyMember => ErrorCode::AlreadyMember,
        GroupError::Removed => ErrorCode::Removed,
        GroupError::BadCertificate | GroupError::NotAMember => ErrorCode::NotInGroup,
        GroupError::Random | GroupError::BadName | GroupError::Damaged | GroupError::TooLarge => {
            ErrorCode::Cancelled
        }
    }
}
