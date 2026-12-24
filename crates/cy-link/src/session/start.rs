//! The start of a session, before any application data: both sides send their versions and every membership
//! event at once, merge what they receive, and check both are still in the group, at least one of them a
//! current member. A side that finds itself or the other one outside the group hands the events to the layer
//! above and closes. Only then does each side send its tag key envelopes (none when one of the two is
//! quarantined); from there on the session carries application data, or membership events only when one of
//! the two is quarantined.

use tokio::io::{AsyncRead, AsyncWrite};
use zeroize::Zeroizing;

use super::advert::VersionRange;
use super::frame::{FrameError, RecordKind, RecordReader, RecordWriter};
use super::host::EndReason;
use super::node::shared::Shared;
use super::record::{decode_members, encode_keys, encode_members};
use crate::identity::DeviceId;

/// Runs the start with `peer`.
pub(crate) async fn exchange<R, W>(
    shared: &Shared,
    writer: &mut RecordWriter<W>,
    reader: &mut RecordReader<R>,
    peer: DeviceId,
) -> Result<(), EndReason>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let members = encode_members(&shared.events());
    let outgoing = async {
        writer
            .write(RecordKind::Hello, &VersionRange::ours().to_bytes())
            .await?;
        writer.write(RecordKind::Members, &members).await
    };
    let incoming = async {
        let hello = expect(reader, RecordKind::Hello).await?;
        let events = expect(reader, RecordKind::Members).await?;
        Ok::<_, EndReason>((hello, events))
    };
    let (sent, got) = tokio::join!(outgoing, incoming);
    sent.map_err(|_| EndReason::Lost)?;
    let (hello, events) = got?;
    let theirs = VersionRange::from_bytes(&hello).ok_or(EndReason::Protocol)?;
    if VersionRange::ours().best_common(theirs).is_none() {
        return Err(EndReason::VersionMismatch);
    }
    let events = decode_members(&events).ok_or(EndReason::Protocol)?;
    shared.merge_members(peer, &events).await?;
    let envelopes = shared.envelopes_for(peer).ok_or(EndReason::NotAMember)?;
    writer
        .write(RecordKind::Keys, &encode_keys(&envelopes))
        .await
        .map_err(|_| EndReason::Lost)
}

/// The next record, which must be of `kind`; a close from the other side ends the start.
async fn expect<R: AsyncRead + Unpin>(
    reader: &mut RecordReader<R>,
    kind: RecordKind,
) -> Result<Zeroizing<Vec<u8>>, EndReason> {
    let record = reader.read().await.map_err(|error| match error {
        FrameError::Io(_) => EndReason::Lost,
        _ => EndReason::Protocol,
    })?;
    if record.kind == RecordKind::Close {
        return Err(EndReason::ClosedByPeer);
    }
    if record.kind != kind {
        return Err(EndReason::Protocol);
    }
    Ok(record.body)
}
