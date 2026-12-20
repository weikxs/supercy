//! Sync state in the history (schema 6): the sync columns of items, sealed sync records, and
//! writing several changes in one transaction.
//!
//! The store knows nothing about the sync protocol: the engine decides what to write and hands
//! the store a list of [`SyncWrite`]s, which are applied together or not at all.

use cy_model::{Hlc, Item, ItemId, SecretBytes};
use rusqlite::{Transaction, params};

use crate::crypto::seal;
use crate::keys::Keys;
use crate::records::{self, Record, Space};
use crate::rows::{to_i64, upsert};
use crate::store::enforce_limits;
use crate::{Limits, Store, StoreError};

/// An item removed by the limits, and whether it came from another device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Evicted {
    /// The item.
    pub id: ItemId,
    /// Whether it came from another device.
    pub remote: bool,
}

/// Apply the limits after the writes.
#[derive(Clone, Copy, Debug)]
pub struct Enforce<'a> {
    /// The limits.
    pub limits: &'a Limits,
    /// When set, every evicted item (and every alias of it) is remembered as evicted until this
    /// time (milliseconds since the Unix epoch), so sync does not bring it back.
    pub remember_until_ms: Option<u64>,
}

/// One change, applied with the others of its list in one transaction.
#[derive(Clone, Debug)]
pub enum SyncWrite {
    /// Insert or replace an item (content and list columns; the sync columns of an existing row
    /// are kept).
    Save(Box<Item>),
    /// What is fixed when an item is created: whether it is never synced, and the device it came
    /// from (`None` for this device).
    Created {
        /// The item.
        id: ItemId,
        /// Whether it is never synced.
        never_sync: bool,
        /// The device it came from, sealed.
        author: Option<[u8; 32]>,
    },
    /// The item is never synced from now on (it turned sensitive).
    NeverSync(ItemId),
    /// The item's newest tombstone and the stamp of its pin register.
    Stamps {
        /// The item.
        id: ItemId,
        /// Newest tombstone.
        deleted_at: Option<Hlc>,
        /// When it was last pinned or unpinned.
        pin_at: Option<Hlc>,
    },
    /// Soft-delete the item: hidden from lists until restored or purged after `until_ms`. Its
    /// letter key is freed for other pinned items.
    Hide {
        /// The item.
        id: ItemId,
        /// Restorable until then.
        until_ms: u64,
        /// The device whose operation deleted it (`None` for this device), sealed.
        by: Option<[u8; 32]>,
    },
    /// Show a soft-deleted item again.
    Show(ItemId),
    /// Remove an item's row.
    Remove(ItemId),
    /// Store a sealed record, replacing one with the same space and key.
    Put(Record),
    /// Remove a record.
    Drop {
        /// Its space.
        space: Space,
        /// Its key.
        key: Vec<u8>,
    },
    /// Store a sealed meta record.
    Meta {
        /// The record's name.
        key: String,
        /// Its value.
        value: SecretBytes,
    },
}

/// Associated data of an item's sealed author.
pub(crate) fn author_aad(id: ItemId) -> Vec<u8> {
    [id.as_bytes().as_slice(), b"\0supercy-author-v1"].concat()
}

/// Associated data of the sealed device that soft-deleted an item.
pub(crate) fn hidden_by_aad(id: ItemId) -> Vec<u8> {
    [id.as_bytes().as_slice(), b"\0supercy-hidden-by-v1"].concat()
}

fn sealed_device(
    keys: &Keys,
    aad: &[u8],
    device: Option<[u8; 32]>,
) -> Result<Option<Vec<u8>>, StoreError> {
    device
        .map(|device| seal(&keys.content, aad, &device))
        .transpose()
}

fn stamp(hlc: Option<Hlc>) -> Option<Vec<u8>> {
    hlc.map(|at| at.to_bytes().to_vec())
}

impl Store {
    /// Applies `writes` in order and then, when asked, the limits, all in one transaction.
    /// Returns the items the limits removed.
    ///
    /// # Errors
    ///
    /// Encryption or database failures; nothing is changed then.
    pub fn apply_sync(
        &mut self,
        writes: Vec<SyncWrite>,
        enforce: Option<Enforce<'_>>,
    ) -> Result<Vec<Evicted>, StoreError> {
        let tx = self.conn.transaction().map_err(StoreError::from_sql)?;
        let mut removed = false;
        for write in writes {
            removed |= apply_one(&tx, &self.keys, write)?;
        }
        let evicted = match enforce {
            Some(enforce) => enforce_and_remember(&tx, &self.keys, enforce)?,
            None => Vec::new(),
        };
        tx.commit().map_err(StoreError::from_sql)?;
        self.purge_if(removed || !evicted.is_empty())?;
        Ok(evicted)
    }

    /// Saves `item` (insert or replace) and applies the limits, in one transaction. Returns the
    /// items the limits removed (which may include `item` itself).
    ///
    /// # Errors
    ///
    /// Encryption or database failures, and [`StoreError::OutOfRange`] for an item too large
    /// to be read back; nothing is changed then.
    pub fn save_enforcing(
        &mut self,
        item: &Item,
        enforce: Enforce<'_>,
    ) -> Result<Vec<Evicted>, StoreError> {
        let tx = self.conn.transaction().map_err(StoreError::from_sql)?;
        upsert(&tx, &self.keys, item)?;
        let evicted = enforce_and_remember(&tx, &self.keys, enforce)?;
        tx.commit().map_err(StoreError::from_sql)?;
        self.purge_if(!evicted.is_empty())?;
        Ok(evicted)
    }
}

fn enforce_and_remember(
    tx: &Transaction<'_>,
    keys: &Keys,
    enforce: Enforce<'_>,
) -> Result<Vec<Evicted>, StoreError> {
    let evicted = enforce_limits(tx, enforce.limits)?;
    if let Some(until) = enforce.remember_until_ms {
        remember_evicted(tx, keys, &evicted, until)?;
    }
    Ok(evicted)
}

/// Applies one write; returns whether something was removed.
fn apply_one(tx: &Transaction<'_>, keys: &Keys, write: SyncWrite) -> Result<bool, StoreError> {
    let update = |sql: &str, params: &[&dyn rusqlite::ToSql]| {
        tx.execute(sql, params)
            .map(|_| ())
            .map_err(StoreError::from_sql)
    };
    match write {
        SyncWrite::Save(item) => upsert(tx, keys, &item)?,
        SyncWrite::Created {
            id,
            never_sync,
            author,
        } => update(
            "UPDATE items SET never_sync = ?1, remote = ?2, author = ?3 WHERE id = ?4",
            params![
                never_sync,
                author.is_some(),
                sealed_device(keys, &author_aad(id), author)?,
                id.as_bytes().as_slice()
            ],
        )?,
        SyncWrite::NeverSync(id) => update(
            "UPDATE items SET never_sync = 1 WHERE id = ?1",
            params![id.as_bytes().as_slice()],
        )?,
        SyncWrite::Stamps {
            id,
            deleted_at,
            pin_at,
        } => update(
            "UPDATE items SET deleted_at = ?1, pin_at = ?2 WHERE id = ?3",
            params![stamp(deleted_at), stamp(pin_at), id.as_bytes().as_slice()],
        )?,
        SyncWrite::Hide { id, until_ms, by } => update(
            "UPDATE items SET hidden_until = ?1, hidden_by = ?2, pin_key = NULL WHERE id = ?3",
            params![
                to_i64(until_ms)?,
                sealed_device(keys, &hidden_by_aad(id), by)?,
                id.as_bytes().as_slice()
            ],
        )?,
        SyncWrite::Show(id) => update(
            "UPDATE items SET hidden_until = NULL, hidden_by = NULL WHERE id = ?1",
            params![id.as_bytes().as_slice()],
        )?,
        SyncWrite::Remove(id) => {
            update(
                "DELETE FROM items WHERE id = ?1",
                params![id.as_bytes().as_slice()],
            )?;
            return Ok(true);
        }
        SyncWrite::Put(record) => records::put(tx, keys, &record)?,
        SyncWrite::Drop { space, key } => {
            records::delete(tx, space, &key)?;
            return Ok(true);
        }
        SyncWrite::Meta { key, value } => crate::meta::write(tx, keys, &key, value.expose())?,
    }
    Ok(false)
}

/// Remembers `evicted` items, and the ids aliased to them, as evicted until `until_ms`.
fn remember_evicted(
    tx: &Transaction<'_>,
    keys: &Keys,
    evicted: &[Evicted],
    until_ms: u64,
) -> Result<(), StoreError> {
    for item in evicted {
        let key = records::blind(keys, item.id.as_bytes());
        let mut names = records::keys_linked(tx, Space::Alias, &key)?;
        for alias in &names {
            records::delete(tx, Space::Alias, alias)?;
        }
        names.push(key.to_vec());
        for name in names {
            let marker = Record {
                space: Space::Evicted,
                key: name,
                link: None,
                until_ms: Some(until_ms),
                value: SecretBytes::new(Vec::new()),
            };
            records::put(tx, keys, &marker)?;
        }
    }
    Ok(())
}
