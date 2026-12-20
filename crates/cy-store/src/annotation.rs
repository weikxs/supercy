//! The annotation source of an edited image (base image, scale and editable document), sealed in
//! a table of its own so the editor can reopen it later. It goes away with its item.

use cy_model::{ItemId, SecretBytes};
use rusqlite::Connection;

use crate::StoreError;
use crate::keys::Keys;
use crate::side::{self, Side};

/// Largest annotation record kept, in bytes.
pub const MAX_ANNOTATION_BYTES: usize = 32 * 1024 * 1024;

/// Associated data: the item id and a fixed tag, so a record cannot move to another item or be
/// mistaken for a body or a thumbnail.
fn aad(id: ItemId) -> Vec<u8> {
    [id.as_bytes().as_slice(), b"\0supercy-annotation-v1"].concat()
}

pub(crate) fn write(
    conn: &Connection,
    keys: &Keys,
    id: ItemId,
    bytes: &[u8],
) -> Result<bool, StoreError> {
    if bytes.is_empty() || bytes.len() > MAX_ANNOTATION_BYTES {
        return Err(StoreError::OutOfRange);
    }
    side::write(conn, keys, Side::Annotations, id, &aad(id), bytes)
}

pub(crate) fn read(
    conn: &Connection,
    keys: &Keys,
    id: ItemId,
) -> Result<Option<SecretBytes>, StoreError> {
    side::read(conn, keys, Side::Annotations, id, &aad(id))
}
