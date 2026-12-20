//! Groups and identities for the session tests.

use tokio::io::duplex;

use super::advert::VersionRange;
use super::frame::{read_frame, write_frame};
use super::handshake::{HandshakeParams, ReplayCache, initiate, respond};
use super::slot::Slot;
use crate::group::Group;
use crate::identity::{DeviceId, Identity, NewDevice};
use crate::membership::Platform;

/// When the test groups' events are stamped.
pub(crate) const FOUNDED_MS: u64 = 60_000;
/// The wall clock of the tests, in the first slot.
pub(crate) const NOW_MS: u64 = 120_000;

/// A group founded by "Demo-Mac".
pub(crate) fn founded() -> (Group, Identity) {
    Group::found(Platform::MacOs, "Demo-Mac", FOUNDED_MS).unwrap()
}

/// `group` with a new device admitted by `by`, and that device.
pub(crate) fn admitted(group: &Group, by: &Identity) -> (Group, Identity) {
    let new = NewDevice::generate().unwrap();
    let key = x25519_dalek::PublicKey::from(new.exchange_secret()).to_bytes();
    let identity = new.into_identity(group.group_id());
    let group = group
        .admit(
            by,
            identity.device_id(),
            key,
            &identity.dx_cert(),
            Platform::Windows,
            FOUNDED_MS,
        )
        .unwrap();
    (group, identity)
}

/// A group of two: the founder and one member.
pub(crate) fn two_members() -> (Group, Identity, Identity) {
    let (group, founder) = founded();
    let (group, member) = admitted(&group, &founder);
    (group, founder, member)
}

/// The current members of `group` other than `except`, with their static keys.
pub(crate) fn members_except(group: &Group, except: DeviceId) -> Vec<(DeviceId, [u8; 32])> {
    group
        .members()
        .members
        .values()
        .filter(|m| m.device != except)
        .map(|m| (m.device, m.dx_public))
        .collect()
}

/// Handshake parameters for `slot` with a nonce of `nonce` bytes.
pub(crate) fn params(slot: u64, nonce: u8) -> HandshakeParams {
    HandshakeParams {
        versions: VersionRange::ours(),
        slot: Slot(slot),
        nonce: [nonce; 16],
    }
}

/// The first message `from` sends to `to` (static key `to_dx`) under `params`.
pub(crate) async fn first_message(
    from: &Identity,
    to: DeviceId,
    to_dx: &[u8; 32],
    params: &HandshakeParams,
) -> Vec<u8> {
    let (mut ours, theirs) = duplex(4096);
    let (_, first) = tokio::join!(
        initiate(&mut ours, from.exchange_secret(), to, to_dx, params),
        async move {
            let mut theirs = theirs;
            read_frame(&mut theirs).await.unwrap()
        }
    );
    first
}

/// What a responder does with `first`: its result and the reply it sent.
pub(crate) async fn answer(
    first: &[u8],
    responder: &Identity,
    members: &[(DeviceId, [u8; 32])],
    params: &HandshakeParams,
    cache: &std::sync::Mutex<ReplayCache>,
) -> (bool, Vec<u8>) {
    let (mut client, mut server) = duplex(4096);
    write_frame(&mut client, first).await.unwrap();
    let accepted = respond(
        &mut server,
        responder.exchange_secret(),
        members,
        params,
        cache,
    )
    .await
    .is_ok();
    let reply = read_frame(&mut client).await.unwrap();
    (accepted, reply)
}

/// The transport keys of a finished handshake between two members: the initiator's, then the responder's.
pub(crate) async fn transports() -> (snow::StatelessTransportState, snow::StatelessTransportState) {
    let (group, founder, member) = two_members();
    let (mut left, mut right) = duplex(4096);
    let cache = std::sync::Mutex::new(ReplayCache::default());
    let bound = params(1, 7);
    let members = members_except(&group, founder.device_id());
    let founder_dx = founder.dx_public();
    let (initiated, responded) = tokio::join!(
        initiate(
            &mut left,
            member.exchange_secret(),
            founder.device_id(),
            &founder_dx,
            &bound
        ),
        respond(
            &mut right,
            founder.exchange_secret(),
            &members,
            &bound,
            &cache
        ),
    );
    (initiated.unwrap().transport, responded.unwrap().transport)
}
