//! The encrypted channel between two devices.
//!
//! A Noise XX handshake (`Noise_XX_25519_ChaChaPoly_BLAKE2s`) encrypts and authenticates everything after it.
//! Its prologue names the protocol, its wire family and what the connection is for, and binds the pairing
//! window's random value; each side's [`hello::Hello`] (the protocol versions it speaks) travels in the
//! handshake messages, so both the prologue and the version lists are part of the handshake hash.
//!
//! For pairing, both sides use static keys made for this one window, so whoever connects during the window
//! learns no long-term key. The pairing code is checked inside the channel with SPAKE2 ([`code`]), whose key
//! confirmation is bound to the handshake hash: a relay running separate channels with each side cannot pass
//! it, and a recording allows no offline guessing. Only after that do the devices introduce themselves
//! ([`introduction`]) with their long-term keys, each signing the handshake hash.

pub mod code;
pub mod hello;
pub mod introduction;
pub mod message;
pub mod noise;

pub use noise::SecureChannel;

/// The newest protocol version this build speaks.
pub const PROTOCOL_VERSION: u32 = 1;
/// The protocol versions this build speaks.
pub const SUPPORTED_VERSIONS: &[u32] = &[PROTOCOL_VERSION];
/// The largest message.
pub const MAX_MESSAGE: usize = 1024 * 1024;
/// The most data one connection may receive.
pub const MAX_SESSION: usize = 64 * 1024 * 1024;
/// The deepest nesting a received CBOR value may have; ours nest a few levels at most.
pub const MAX_CBOR_DEPTH: usize = 16;

#[cfg(test)]
mod tests;
