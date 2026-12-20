//! Sealed values kept per item in tables of their own (schema 8): thumbnails and annotation
//! sources. A row goes away with its item (a trigger on `items`).

use cy_model::{ItemId, SecretBytes};
use rusqlite::{Connection, OptionalExtension, params};

use crate::StoreError;
use crate::crypto::{open, seal};
use crate::keys::Keys;

/// A table of sealed values keyed by item id.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Side {
    /// `item_thumbs`.
    Thumbs,
    /// `item_annotations`.
    Annotations,
}

impl Side {
    const fn upsert_sql(self) -> &'static str {
        match self {
            Self::Thumbs => {
                "INSERT INTO item_thumbs (id, sealed)
                 SELECT ?1, ?2 WHERE EXISTS (SELECT 1 FROM items WHERE id = ?1)
                 ON CONFLICT(id) DO UPDATE SET sealed = excluded.sealed"
            }
            Self::Annotations => {
                "INSERT INTO item_annotations (id, sealed)
                 SELECT ?1, ?2 WHERE EXISTS (SELECT 1 FROM items WHERE id = ?1)
                 ON CONFLICT(id) DO UPDATE SET sealed = excluded.sealed"
            }
        }
    }

    const fn select_sql(self) -> &'static str {
        match self {
            Self::Thumbs => "SELECT sealed FROM item_thumbs WHERE id = ?1",
            Self::Annotations => "SELECT sealed FROM item_annotations WHERE id = ?1",
        }
    }
}

/// Seals `plain` with `aad` and stores it for item `id`, replacing an earlier value; returns
/// whether the item exists (nothing is stored when it does not).
pub(crate) fn write(
    conn: &Connection,
    keys: &Keys,
    side: Side,
    id: ItemId,
    aad: &[u8],
    plain: &[u8],
) -> Result<bool, StoreError> {
    let sealed = seal(&keys.content, aad, plain)?;
    let changed = conn
        .execute(side.upsert_sql(), params![id.as_bytes().as_slice(), sealed])
        .map_err(StoreError::from_sql)?;
    Ok(changed > 0)
}

/// The value stored for item `id`, opened with `aad`.
pub(crate) fn read(
    conn: &Connection,
    keys: &Keys,
    side: Side,
    id: ItemId,
    aad: &[u8],
) -> Result<Option<SecretBytes>, StoreError> {
    let sealed: Option<Vec<u8>> = conn
        .query_row(
            side.select_sql(),
            params![id.as_bytes().as_slice()],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from_sql)?;
    sealed
        .map(|sealed| {
            open(&keys.content, aad, &sealed).map(|plain| SecretBytes::new(plain.to_vec()))
        })
        .transpose()
}
