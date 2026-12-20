//! Records inside a session, padded so that their sizes say little.
//!
//! A record is a kind byte, a four-byte length, the body and zero padding up to its bucket: 256 B, 1 KiB,
//! 4 KiB, then the next power of two up to [`MAX_RECORD`] (1 MiB). The padded record is encrypted in Noise
//! messages of at most 65 535 bytes, each sent with a two-byte length. A heartbeat is an empty record, so it
//! is always 256 bytes. The receiver checks the length against the bucket and that the padding is zero.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use snow::StatelessTransportState;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use zeroize::Zeroizing;

/// The largest padded record.
pub const MAX_RECORD: usize = 1024 * 1024;
/// The kind byte and the length.
pub const RECORD_HEADER: usize = 5;
/// The largest body: an application frame of at most this many bytes fits one record.
pub const MAX_BODY: usize = MAX_RECORD - RECORD_HEADER;
/// The smallest buckets; above the last one, records grow in powers of two.
pub const SMALL_BUCKETS: [usize; 3] = [256, 1024, 4096];
const MAX_NOISE_MESSAGE: usize = 65_535;
const TAG_LEN: usize = 16;
/// The plaintext of one Noise message.
const CHUNK: usize = MAX_NOISE_MESSAGE - TAG_LEN;
const LENGTH_PREFIX: u64 = 2;

/// What a record carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordKind {
    /// The protocol versions, first in each direction.
    Hello,
    /// Membership events.
    Members,
    /// Tag key envelopes.
    Keys,
    /// An application frame.
    Data,
    /// Nothing; keeps the session alive.
    Heartbeat,
    /// The sender closes the session.
    Close,
}

impl RecordKind {
    const fn code(self) -> u8 {
        match self {
            Self::Hello => 1,
            Self::Members => 2,
            Self::Keys => 3,
            Self::Data => 4,
            Self::Heartbeat => 5,
            Self::Close => 6,
        }
    }

    const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Hello),
            2 => Some(Self::Members),
            3 => Some(Self::Keys),
            4 => Some(Self::Data),
            5 => Some(Self::Heartbeat),
            6 => Some(Self::Close),
            _ => None,
        }
    }
}

/// Why a record could not be sent or received.
#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    /// The connection broke or closed.
    #[error("the connection was lost")]
    Io(#[from] io::Error),
    /// A frame could not be decrypted, or a record is malformed.
    #[error("the connection was tampered with")]
    Tampered,
    /// A body is larger than [`MAX_BODY`].
    #[error("the data is larger than allowed")]
    TooLarge,
}

/// The padded size of a record of `len` bytes (header included); `None` above [`MAX_RECORD`].
#[must_use]
pub fn bucket(len: usize) -> Option<usize> {
    if len > MAX_RECORD {
        return None;
    }
    let small = SMALL_BUCKETS.iter().copied().find(|size| len <= *size);
    Some(small.unwrap_or_else(|| len.next_power_of_two()))
}

/// Writes one frame: a two-byte big-endian length and the bytes.
pub(crate) async fn write_frame<S: AsyncWrite + Unpin>(
    stream: &mut S,
    frame: &[u8],
) -> io::Result<()> {
    let len = u16::try_from(frame.len()).map_err(|_| io::Error::other("frame too large"))?;
    stream.write_u16(len).await?;
    stream.write_all(frame).await?;
    stream.flush().await
}

/// Reads one frame written by [`write_frame`].
pub(crate) async fn read_frame<S: AsyncRead + Unpin>(stream: &mut S) -> io::Result<Vec<u8>> {
    let len = stream.read_u16().await?;
    let mut frame = vec![0u8; usize::from(len)];
    stream.read_exact(&mut frame).await?;
    Ok(frame)
}

/// The sending half of a session.
pub struct RecordWriter<W> {
    io: W,
    transport: Arc<StatelessTransportState>,
    nonce: u64,
    traffic: Arc<AtomicU64>,
}

impl<W: AsyncWrite + Unpin> RecordWriter<W> {
    /// Sends on `io` with `transport`; the bytes sent are added to `traffic`.
    #[must_use]
    pub fn new(io: W, transport: Arc<StatelessTransportState>, traffic: Arc<AtomicU64>) -> Self {
        Self {
            io,
            transport,
            nonce: 0,
            traffic,
        }
    }

    /// Sends one record.
    ///
    /// # Errors
    ///
    /// Returns [`FrameError::TooLarge`] for a body over [`MAX_BODY`], or a connection error.
    pub async fn write(&mut self, kind: RecordKind, body: &[u8]) -> Result<(), FrameError> {
        let size = bucket(RECORD_HEADER + body.len()).ok_or(FrameError::TooLarge)?;
        let len = u32::try_from(body.len()).map_err(|_| FrameError::TooLarge)?;
        let mut plain = Zeroizing::new(vec![0u8; size]);
        plain[0] = kind.code();
        plain[1..RECORD_HEADER].copy_from_slice(&len.to_be_bytes());
        plain[RECORD_HEADER..RECORD_HEADER + body.len()].copy_from_slice(body);
        let mut frame = vec![0u8; MAX_NOISE_MESSAGE];
        for chunk in plain.chunks(CHUNK) {
            let written = self
                .transport
                .write_message(self.nonce, chunk, &mut frame)
                .map_err(|_| FrameError::Tampered)?;
            self.nonce += 1;
            let len = u16::try_from(written).map_err(|_| FrameError::TooLarge)?;
            self.io.write_u16(len).await?;
            self.io.write_all(&frame[..written]).await?;
            self.traffic
                .fetch_add(LENGTH_PREFIX + u64::from(len), Ordering::Relaxed);
        }
        self.io.flush().await?;
        Ok(())
    }

    /// Stops sending.
    pub async fn shutdown(&mut self) {
        let _ = self.io.shutdown().await;
    }
}

/// The receiving half of a session.
pub struct RecordReader<R> {
    io: R,
    transport: Arc<StatelessTransportState>,
    nonce: u64,
    traffic: Arc<AtomicU64>,
}

/// One received record.
#[derive(Debug)]
pub struct Record {
    /// Its kind.
    pub kind: RecordKind,
    /// Its body, without padding.
    pub body: Zeroizing<Vec<u8>>,
}

impl<R: AsyncRead + Unpin> RecordReader<R> {
    /// Receives on `io` with `transport`; the bytes received are added to `traffic`.
    #[must_use]
    pub fn new(io: R, transport: Arc<StatelessTransportState>, traffic: Arc<AtomicU64>) -> Self {
        Self {
            io,
            transport,
            nonce: 0,
            traffic,
        }
    }

    /// Receives one record.
    ///
    /// # Errors
    ///
    /// Returns [`FrameError::Tampered`] for a frame that does not decrypt, an unknown kind, a length that
    /// does not fit the padding or non-zero padding; [`FrameError::TooLarge`]; or a connection error.
    pub async fn read(&mut self) -> Result<Record, FrameError> {
        let first = self.decrypt_frame().await?;
        if first.len() < RECORD_HEADER {
            return Err(FrameError::Tampered);
        }
        let kind = RecordKind::from_code(first[0]).ok_or(FrameError::Tampered)?;
        let mut len = [0u8; 4];
        len.copy_from_slice(&first[1..RECORD_HEADER]);
        let len = usize::try_from(u32::from_be_bytes(len)).map_err(|_| FrameError::TooLarge)?;
        let size = RECORD_HEADER
            .checked_add(len)
            .and_then(bucket)
            .ok_or(FrameError::TooLarge)?;
        if first.len() != size.min(CHUNK) {
            return Err(FrameError::Tampered);
        }
        let mut plain = Zeroizing::new(Vec::with_capacity(size));
        plain.extend_from_slice(&first);
        while plain.len() < size {
            let next = self.decrypt_frame().await?;
            if next.is_empty() || plain.len() + next.len() > size {
                return Err(FrameError::Tampered);
            }
            plain.extend_from_slice(&next);
        }
        let body_end = RECORD_HEADER + len;
        if plain[body_end..].iter().any(|b| *b != 0) {
            return Err(FrameError::Tampered);
        }
        Ok(Record {
            kind,
            body: Zeroizing::new(plain[RECORD_HEADER..body_end].to_vec()),
        })
    }

    async fn decrypt_frame(&mut self) -> Result<Zeroizing<Vec<u8>>, FrameError> {
        let frame = read_frame(&mut self.io).await?;
        let mut plain = Zeroizing::new(vec![0u8; frame.len()]);
        let len = self
            .transport
            .read_message(self.nonce, &frame, &mut plain)
            .map_err(|_| FrameError::Tampered)?;
        self.nonce += 1;
        self.traffic.fetch_add(
            LENGTH_PREFIX + u64::try_from(frame.len()).unwrap_or(u64::MAX),
            Ordering::Relaxed,
        );
        plain.truncate(len);
        Ok(plain)
    }
}

#[cfg(test)]
mod tests;
