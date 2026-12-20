//! Helpers shared by the sync tests: demo devices, ids, content and a member list.

#![allow(dead_code, reason = "each test file uses some of the helpers")]

use std::collections::BTreeSet;

use cy_link::identity::device_tag;
use cy_link::{DeviceId, GroupId, Identity};
use cy_model::{
    FingerprintKey, Hlc, ImageFormat, ItemId, PNG_SIGNATURE, Representation, SecretBytes,
    SecretString,
};
use cy_sync::{MemberCheck, OpBody, SignedOp};

/// The demo group.
pub const GROUP: GroupId = [0x42; 16];
/// A fixed wall-clock time for the tests.
pub const NOW_MS: u64 = 1_700_000_000_000;

/// Demo device `n`.
pub fn device(n: u8) -> Identity {
    Identity::from_seeds(&[n; 32], &[n.wrapping_add(100); 32], &GROUP)
}

/// A stamp of `identity`'s clock.
pub fn stamp(identity: &Identity, wall_ms: u64) -> Hlc {
    Hlc::new(wall_ms, 0, device_tag(identity.device_id()))
}

/// Item id `n`.
pub fn id(n: u8) -> ItemId {
    ItemId::from_bytes([n; 16])
}

/// A fingerprint key.
pub fn key(n: u8) -> FingerprintKey {
    FingerprintKey::from_bytes([n; 32])
}

/// Plain text.
pub fn text(value: &str) -> Representation {
    Representation::PlainText(SecretString::from(value))
}

/// The bytes of a PNG header of `width` × `height`, followed by `extra` zero bytes.
pub fn png_bytes(width: u32, height: u32, extra: usize) -> Vec<u8> {
    let mut bytes = PNG_SIGNATURE.to_vec();
    bytes.extend_from_slice(&[0, 0, 0, 13]);
    bytes.extend_from_slice(b"IHDR");
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.resize(bytes.len() + extra, 0);
    bytes
}

/// An image representation (its size left for the receiver to read).
pub fn image(format: ImageFormat, bytes: Vec<u8>) -> Representation {
    Representation::Image {
        format,
        width: 0,
        height: 0,
        bytes: SecretBytes::new(bytes),
    }
}

/// A push of `reps` as item `item`, last used at `at`.
pub fn push(item: ItemId, at: Hlc, reps: Vec<Representation>) -> OpBody {
    OpBody::Push {
        id: item,
        last_used: at,
        reps,
    }
}

/// `body` signed by `author` as its operation `seq`.
pub fn signed(author: &Identity, seq: u64, body: OpBody) -> SignedOp {
    SignedOp::sign(author, &GROUP, seq, body)
}

/// A fixed member list.
pub struct Members(pub BTreeSet<DeviceId>);

impl MemberCheck for Members {
    fn is_member(&self, device: DeviceId) -> bool {
        self.0.contains(&device)
    }
}

/// The member list of these devices.
pub fn members(devices: &[&Identity]) -> Members {
    Members(devices.iter().map(|d| d.device_id()).collect())
}
