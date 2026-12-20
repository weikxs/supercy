//! The sync messages and their CBOR encoding.
//!
//! Every frame is a map `{0: version, 1: kind, 2: body}` with integer keys. Decoding is strict:
//! a frame is at most [`MAX_FRAME_BYTES`], nests at most [`MAX_DEPTH`] deep, holds only the kinds
//! of values the format uses, and every map has exactly the keys its kind defines. Messages
//! larger than a frame (an image) travel as [`Chunk`]s that a [`Reassembler`] puts back together,
//! up to [`MAX_MESSAGE_BYTES`].

mod body;
mod scan;
mod value;

use std::fmt;

use ciborium::Value;
use zeroize::Zeroizing;

use crate::limits::{
    MAX_BATCH_OPS, MAX_CHUNKS, MAX_DEPTH, MAX_FRAME_BYTES, MAX_MESSAGE_BYTES, PROTOCOL_VERSION,
};
use crate::op::{OpBody, SignedOp};
pub use scan::MAX_VALUES;
use value::{Fields, array, boolean, bytes, int, small, uint};

const KEY_VERSION: u64 = 0;
const KEY_KIND: u64 = 1;
const KEY_BODY: u64 = 2;

const KIND_HELLO: u64 = 1;
const KIND_OP: u64 = 2;
const KIND_CATCH_UP_REQUEST: u64 = 3;
const KIND_CATCH_UP_BATCH: u64 = 4;
const KIND_CHUNK: u64 = 5;

const FIELD_1: u64 = 1;
const FIELD_2: u64 = 2;
const FIELD_3: u64 = 3;

/// Room left in a frame for the envelope around a chunk's bytes.
const CHUNK_ENVELOPE: usize = 64;
/// Bytes of a message carried by one chunk.
pub const CHUNK_BYTES: usize = MAX_FRAME_BYTES - CHUNK_ENVELOPE;

/// Why bytes received are not a sync message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    /// Larger than a frame or a reassembled message may be.
    #[error("the sync message is too large")]
    TooLarge,
    /// Nested deeper than [`MAX_DEPTH`].
    #[error("the sync message is nested too deeply")]
    TooDeep,
    /// More values, operations or representations than allowed.
    #[error("the sync message has too many parts")]
    TooMany,
    /// Not a sync message of this version's format.
    #[error("the sync message is not understood")]
    Malformed,
    /// A protocol version this device does not speak.
    #[error("sync protocol version {0} is not supported")]
    Version(u64),
}

/// A message too large to send even in chunks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the sync message is larger than 8 MiB")]
pub struct MessageTooLarge;

/// The first message of a session, in each direction: the versions spoken and how far this
/// device has received the other's operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hello {
    /// The oldest protocol version spoken.
    pub min_version: u64,
    /// The newest protocol version spoken.
    pub max_version: u64,
    /// The highest of the other device's sequence numbers received without a gap.
    pub received_seq: u64,
}

impl Hello {
    /// This version's hello, saying operations up to `received_seq` arrived.
    #[must_use]
    pub const fn new(received_seq: u64) -> Self {
        Self {
            min_version: PROTOCOL_VERSION,
            max_version: PROTOCOL_VERSION,
            received_seq,
        }
    }

    /// The newest version both sides speak, if any.
    #[must_use]
    pub fn common_version(&self, other: &Self) -> Option<u64> {
        let low = self.min_version.max(other.min_version);
        let high = self.max_version.min(other.max_version);
        (low <= high).then_some(high)
    }
}

/// Asks for the other device's operations after sequence number `after_seq`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatchUpRequest {
    /// The last sequence number already received.
    pub after_seq: u64,
}

/// Operations sent in answer to a [`CatchUpRequest`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatchUpBatch {
    /// The operations, in sequence order. Old, superseded and never-synced ones are left out.
    pub ops: Vec<SignedOp>,
    /// Every operation up to this number has been considered: the receiver may move its cursor
    /// here after applying the batch.
    pub through_seq: u64,
    /// Whether more is waiting (ask again after `through_seq`).
    pub more: bool,
}

/// One part of a message larger than a frame.
#[derive(Clone, PartialEq, Eq)]
pub struct Chunk {
    /// Which part, from 0.
    pub index: u16,
    /// How many parts.
    pub count: u16,
    /// The part's bytes.
    pub bytes: Vec<u8>,
}

impl fmt::Debug for Chunk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Chunk")
            .field("index", &self.index)
            .field("count", &self.count)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

/// A sync message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// Opens the session.
    Hello(Hello),
    /// One operation, sent as it happens.
    Op(SignedOp),
    /// Asks for missed operations.
    CatchUpRequest(CatchUpRequest),
    /// Missed operations.
    CatchUpBatch(CatchUpBatch),
    /// A part of a larger message.
    Chunk(Chunk),
}

impl Message {
    /// The message's bytes; wiped when dropped.
    #[must_use]
    pub fn encode(&self) -> Zeroizing<Vec<u8>> {
        let (kind, body) = match self {
            Self::Hello(hello) => (
                KIND_HELLO,
                map(vec![
                    (FIELD_1, int(hello.min_version)),
                    (FIELD_2, int(hello.max_version)),
                    (FIELD_3, int(hello.received_seq)),
                ]),
            ),
            Self::Op(op) => (KIND_OP, body::op_value(op)),
            Self::CatchUpRequest(request) => (
                KIND_CATCH_UP_REQUEST,
                map(vec![(FIELD_1, int(request.after_seq))]),
            ),
            Self::CatchUpBatch(batch) => (
                KIND_CATCH_UP_BATCH,
                map(vec![
                    (
                        FIELD_1,
                        Value::Array(batch.ops.iter().map(body::op_value).collect()),
                    ),
                    (FIELD_2, int(batch.through_seq)),
                    (FIELD_3, Value::Bool(batch.more)),
                ]),
            ),
            Self::Chunk(chunk) => (
                KIND_CHUNK,
                map(vec![
                    (FIELD_1, int(u64::from(chunk.index))),
                    (FIELD_2, int(u64::from(chunk.count))),
                    (FIELD_3, Value::Bytes(chunk.bytes.clone())),
                ]),
            ),
        };
        to_bytes(&map(vec![
            (KEY_VERSION, int(PROTOCOL_VERSION)),
            (KEY_KIND, int(kind)),
            (KEY_BODY, body),
        ]))
    }

    /// The frames that carry this message: itself, or its chunks when it is larger than
    /// [`MAX_FRAME_BYTES`].
    ///
    /// # Errors
    ///
    /// [`MessageTooLarge`] above [`MAX_MESSAGE_BYTES`].
    pub fn frames(&self) -> Result<Vec<Zeroizing<Vec<u8>>>, MessageTooLarge> {
        let encoded = self.encode();
        if encoded.len() <= MAX_FRAME_BYTES {
            return Ok(vec![encoded]);
        }
        if encoded.len() > MAX_MESSAGE_BYTES {
            return Err(MessageTooLarge);
        }
        let count =
            u16::try_from(encoded.len().div_ceil(CHUNK_BYTES)).map_err(|_| MessageTooLarge)?;
        Ok(encoded
            .chunks(CHUNK_BYTES)
            .zip(0u16..)
            .map(|(part, index)| {
                Self::Chunk(Chunk {
                    index,
                    count,
                    bytes: part.to_vec(),
                })
                .encode()
            })
            .collect())
    }

    /// Reads one frame.
    ///
    /// # Errors
    ///
    /// [`DecodeError`] for anything but a well-formed message of this version within the limits.
    pub fn decode(frame: &[u8]) -> Result<Self, DecodeError> {
        if frame.len() > MAX_FRAME_BYTES {
            return Err(DecodeError::TooLarge);
        }
        decode_bytes(frame)
    }

    /// Reads a whole message kept by this device (such as its own operation log), which may be
    /// larger than one frame: up to [`MAX_MESSAGE_BYTES`], with every other check of
    /// [`Message::decode`]. Never use it for bytes from the network; those arrive as frames.
    ///
    /// # Errors
    ///
    /// [`DecodeError`] as for [`Message::decode`], and [`DecodeError::TooLarge`] above
    /// [`MAX_MESSAGE_BYTES`].
    pub fn decode_whole(bytes: &[u8]) -> Result<Self, DecodeError> {
        if bytes.len() > MAX_MESSAGE_BYTES {
            return Err(DecodeError::TooLarge);
        }
        decode_bytes(bytes)
    }
}

/// The canonical CBOR of an operation's body, which its signature covers.
#[must_use]
pub fn encode_body(body: &OpBody) -> Zeroizing<Vec<u8>> {
    to_bytes(&body::body_value(body))
}

fn to_bytes(value: &Value) -> Zeroizing<Vec<u8>> {
    let mut bytes = Vec::new();
    // Serializing an in-memory value into a Vec cannot fail.
    let _ = ciborium::ser::into_writer(value, &mut bytes);
    Zeroizing::new(bytes)
}

fn map(pairs: Vec<(u64, Value)>) -> Value {
    Value::Map(
        pairs
            .into_iter()
            .map(|(key, value)| (int(key), value))
            .collect(),
    )
}

fn decode_bytes(encoded: &[u8]) -> Result<Message, DecodeError> {
    scan::scan(encoded)?;
    let value: Value = ciborium::de::from_reader_with_recursion_limit(encoded, 2 * MAX_DEPTH)
        .map_err(|_| DecodeError::Malformed)?;
    let mut fields = Fields::read(value, &[KEY_VERSION, KEY_KIND, KEY_BODY], &[])?;
    let version = uint(&fields.take(KEY_VERSION)?)?;
    if version != PROTOCOL_VERSION {
        return Err(DecodeError::Version(version));
    }
    let kind = uint(&fields.take(KEY_KIND)?)?;
    let body = fields.take(KEY_BODY)?;
    match kind {
        KIND_HELLO => {
            let mut fields = Fields::read(body, &[FIELD_1, FIELD_2, FIELD_3], &[])?;
            Ok(Message::Hello(Hello {
                min_version: uint(&fields.take(FIELD_1)?)?,
                max_version: uint(&fields.take(FIELD_2)?)?,
                received_seq: uint(&fields.take(FIELD_3)?)?,
            }))
        }
        KIND_OP => body::op_from_value(body).map(Message::Op),
        KIND_CATCH_UP_REQUEST => {
            let mut fields = Fields::read(body, &[FIELD_1], &[])?;
            Ok(Message::CatchUpRequest(CatchUpRequest {
                after_seq: uint(&fields.take(FIELD_1)?)?,
            }))
        }
        KIND_CATCH_UP_BATCH => {
            let mut fields = Fields::read(body, &[FIELD_1, FIELD_2, FIELD_3], &[])?;
            Ok(Message::CatchUpBatch(CatchUpBatch {
                ops: array(fields.take(FIELD_1)?, MAX_BATCH_OPS)?
                    .into_iter()
                    .map(body::op_from_value)
                    .collect::<Result<_, _>>()?,
                through_seq: uint(&fields.take(FIELD_2)?)?,
                more: boolean(&fields.take(FIELD_3)?)?,
            }))
        }
        KIND_CHUNK => {
            let mut fields = Fields::read(body, &[FIELD_1, FIELD_2, FIELD_3], &[])?;
            Ok(Message::Chunk(Chunk {
                index: small(&fields.take(FIELD_1)?)?,
                count: small(&fields.take(FIELD_2)?)?,
                bytes: bytes(fields.take(FIELD_3)?)?,
            }))
        }
        _ => Err(DecodeError::Malformed),
    }
}

/// Puts a chunked message back together. Chunks arrive in order on one session; anything else
/// is an error and starts over.
#[derive(Default)]
pub struct Reassembler {
    count: u16,
    received: u16,
    bytes: Zeroizing<Vec<u8>>,
}

impl fmt::Debug for Reassembler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reassembler")
            .field("count", &self.count)
            .field("received", &self.received)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

impl Reassembler {
    /// Takes the next chunk: the whole message once its last chunk is in, `None` before.
    ///
    /// # Errors
    ///
    /// [`DecodeError`] for a chunk out of order, too many or too large chunks, a whole message
    /// that does not decode, or one that is itself a chunk. The reassembler starts over then.
    pub fn push(&mut self, chunk: Chunk) -> Result<Option<Message>, DecodeError> {
        let result = self.accept(chunk);
        if !matches!(result, Ok(None)) {
            *self = Self::default();
        }
        result
    }

    fn accept(&mut self, chunk: Chunk) -> Result<Option<Message>, DecodeError> {
        let Chunk {
            index,
            count,
            bytes,
        } = chunk;
        let count_ok = (2..=MAX_CHUNKS).contains(&usize::from(count));
        let in_order = index == self.received && (self.received == 0 || count == self.count);
        if !count_ok || !in_order || bytes.is_empty() {
            return Err(DecodeError::Malformed);
        }
        if self.bytes.len() + bytes.len() > MAX_MESSAGE_BYTES {
            return Err(DecodeError::TooLarge);
        }
        self.count = count;
        self.received += 1;
        self.bytes.extend(bytes);
        if self.received < self.count {
            return Ok(None);
        }
        match decode_bytes(&self.bytes)? {
            Message::Chunk(_) => Err(DecodeError::Malformed),
            message => Ok(Some(message)),
        }
    }
}
