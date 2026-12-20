//! The annotation source of an edited image (base image, scale and editable document), sealed in
//! its own column so the editor can reopen it later. It goes away with its item.

use cy_model::{ItemId, SecretBytes};
use rusqlite::{Connection, OptionalExtension, params};

use crate::StoreError;
use crate::crypto::{open, seal};
use crate::keys::Keys;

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
    let sealed = seal(&keys.content, &aad(id), bytes)?;
    let changed = conn
        .execute(
            "UPDATE items SET annotation = ?1 WHERE id = ?2",
            params![sealed, id.as_bytes().as_slice()],
        )
        .map_err(StoreError::from_sql)?;
    Ok(changed > 0)
}

pub(crate) fn read(
    conn: &Connection,
    keys: &Keys,
    id: ItemId,
) -> Result<Option<SecretBytes>, StoreError> {
    let sealed: Option<Option<Vec<u8>>> = conn
        .query_row(
            "SELECT annotation FROM items WHERE id = ?1",
            params![id.as_bytes().as_slice()],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from_sql)?;
    sealed
        .flatten()
        .map(|sealed| {
            open(&keys.content, &aad(id), &sealed).map(|plain| SecretBytes::new(plain.to_vec()))
        })
        .transpose()
}
