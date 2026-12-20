//! Small image thumbnails, sealed in a table of their own so the history list can show them
//! without decrypting (or reading) the full image.

use cy_model::{ItemId, SecretBytes};
use rusqlite::Connection;

use crate::StoreError;
use crate::keys::Keys;
use crate::side::{self, Side};

/// Largest thumbnail kept, in bytes.
pub const MAX_THUMBNAIL_BYTES: usize = 256 * 1024;

/// Associated data: the item id and a fixed tag, so a thumbnail cannot move to another item or be
/// mistaken for a body.
fn aad(id: ItemId) -> Vec<u8> {
    [id.as_bytes().as_slice(), b"\0supercy-thumbnail-v1"].concat()
}

pub(crate) fn write(
    conn: &Connection,
    keys: &Keys,
    id: ItemId,
    png: &[u8],
) -> Result<bool, StoreError> {
    if png.is_empty() || png.len() > MAX_THUMBNAIL_BYTES {
        return Err(StoreError::OutOfRange);
    }
    side::write(conn, keys, Side::Thumbs, id, &aad(id), png)
}

pub(crate) fn read(
    conn: &Connection,
    keys: &Keys,
    id: ItemId,
) -> Result<Option<SecretBytes>, StoreError> {
    side::read(conn, keys, Side::Thumbs, id, &aad(id))
}
