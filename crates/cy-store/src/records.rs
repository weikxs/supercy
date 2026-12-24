//! Sealed sync records: small values the sync engine keeps besides the items (aliases, pending
//! facts, tombstones, eviction markers, its own operation log, receive cursors, catch-up
//! allowances).
//!
//! A record is named by its space and a key. Keys that name an item or a device are keyed hashes
//! ([`Store::blind`]), so no id is stored in the clear; the value is sealed with the content key,
//! bound to its space and key. A record may carry a `link` (another keyed hash, or a
//! fingerprint) to find it by, and a time after which it is purged.

use cy_model::SecretBytes;
use rusqlite::{Connection, OptionalExtension, params};

use crate::crypto::{open, seal};
use crate::keys::Keys;
use crate::rows::to_i64;
use crate::{Store, StoreError};

/// What a sync record holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Space {
    /// Another device's id for a local item with the same content.
    Alias,
    /// Facts about an id that is not known here yet.
    Pending,
    /// A deleted item whose content is gone: its fingerprint and sync state.
    Tombstone,
    /// An item removed by this device's limits, so sync does not bring it back.
    Evicted,
    /// One of this device's signed operations, by sequence number.
    OwnOp,
    /// How far a peer's operations have arrived.
    Cursor,
    /// What catch-up sent a peer recently.
    Allowance,
}

impl Space {
    const fn code(self) -> i64 {
        match self {
            Self::Alias => 1,
            Self::Pending => 2,
            Self::Tombstone => 3,
            Self::Evicted => 4,
            Self::OwnOp => 5,
            Self::Cursor => 6,
            Self::Allowance => 7,
        }
    }
}

/// One sealed sync record.
#[derive(Clone, Debug)]
pub struct Record {
    /// What it holds.
    pub space: Space,
    /// Its name within the space.
    pub key: Vec<u8>,
    /// What it can be found by, if anything.
    pub link: Option<Vec<u8>>,
    /// When it is purged (milliseconds since the Unix epoch), if ever.
    pub until_ms: Option<u64>,
    /// Its value, sealed when stored.
    pub value: SecretBytes,
}

/// Associated data: a fixed prefix, the space and the key, so a value cannot move to another
/// record.
fn aad(space: Space, key: &[u8]) -> Vec<u8> {
    [
        b"supercy-sync-record\0".as_slice(),
        &space.code().to_be_bytes(),
        key,
    ]
    .concat()
}

pub(crate) fn blind(keys: &Keys, bytes: &[u8]) -> [u8; 32] {
    *blake3::keyed_hash(&keys.index, bytes).as_bytes()
}

pub(crate) fn put(conn: &Connection, keys: &Keys, record: &Record) -> Result<(), StoreError> {
    let sealed = seal(
        &keys.content,
        &aad(record.space, &record.key),
        record.value.expose(),
    )?;
    let until = record.until_ms.map(to_i64).transpose()?;
    conn.execute(
        "INSERT INTO sync_records (space, key, link, until, value) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(space, key) DO UPDATE SET link = ?3, until = ?4, value = ?5",
        params![record.space.code(), record.key, record.link, until, sealed],
    )
    .map_err(StoreError::from_sql)?;
    Ok(())
}

pub(crate) fn delete(conn: &Connection, space: Space, key: &[u8]) -> Result<(), StoreError> {
    conn.execute(
        "DELETE FROM sync_records WHERE space = ?1 AND key = ?2",
        params![space.code(), key],
    )
    .map_err(StoreError::from_sql)?;
    Ok(())
}

pub(crate) fn keys_linked(
    conn: &Connection,
    space: Space,
    link: &[u8],
) -> Result<Vec<Vec<u8>>, StoreError> {
    let mut statement = conn
        .prepare("SELECT key FROM sync_records WHERE space = ?1 AND link = ?2")
        .map_err(StoreError::from_sql)?;
    statement
        .query_map(params![space.code(), link], |row| row.get(0))
        .and_then(|rows| rows.collect())
        .map_err(StoreError::from_sql)
}

impl Store {
    /// The keyed hash that names a sync record about `bytes` (an item or device id).
    #[must_use]
    pub fn blind(&self, bytes: &[u8]) -> [u8; 32] {
        blind(&self.keys, bytes)
    }

    /// The value of record `key` in `space`, if any.
    ///
    /// # Errors
    ///
    /// Database failures, or [`StoreError::Unseal`] when it cannot be decrypted.
    pub fn record(&self, space: Space, key: &[u8]) -> Result<Option<SecretBytes>, StoreError> {
        let sealed: Option<Vec<u8>> = self
            .conn
            .query_row(
                "SELECT value FROM sync_records WHERE space = ?1 AND key = ?2",
                params![space.code(), key],
                |row| row.get(0),
            )
            .optional()
            .map_err(StoreError::from_sql)?;
        sealed
            .map(|sealed| self.open_record(space, key, &sealed))
            .transpose()
    }

    /// The records in `space` linked to `link`, as `(key, value)`. Records that cannot be
    /// decrypted are left out.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn records_linked(
        &self,
        space: Space,
        link: &[u8],
    ) -> Result<Vec<(Vec<u8>, SecretBytes)>, StoreError> {
        self.select_records(
            "SELECT key, value FROM sync_records WHERE space = ?1 AND link = ?2",
            space,
            link,
        )
    }

    /// How many records `space` holds, or only those linked to `link` when it is given. Counted
    /// without opening any.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn count_records(&self, space: Space, link: Option<&[u8]>) -> Result<u64, StoreError> {
        let count: i64 = match link {
            Some(link) => self.conn.query_row(
                "SELECT COUNT(*) FROM sync_records WHERE space = ?1 AND link = ?2",
                params![space.code(), link],
                |row| row.get(0),
            ),
            None => self.conn.query_row(
                "SELECT COUNT(*) FROM sync_records WHERE space = ?1",
                params![space.code()],
                |row| row.get(0),
            ),
        }
        .map_err(StoreError::from_sql)?;
        u64::try_from(count).map_err(|_| StoreError::Corrupt)
    }

    /// The records in `space` whose key sorts after `after`, in key order, as `(key, value)`.
    /// Records that cannot be decrypted are left out.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn records_after(
        &self,
        space: Space,
        after: &[u8],
    ) -> Result<Vec<(Vec<u8>, SecretBytes)>, StoreError> {
        self.select_records(
            "SELECT key, value FROM sync_records WHERE space = ?1 AND key > ?2 ORDER BY key",
            space,
            after,
        )
    }

    fn select_records(
        &self,
        sql: &str,
        space: Space,
        argument: &[u8],
    ) -> Result<Vec<(Vec<u8>, SecretBytes)>, StoreError> {
        let mut statement = self.conn.prepare(sql).map_err(StoreError::from_sql)?;
        let rows: Vec<(Vec<u8>, Vec<u8>)> = statement
            .query_map(params![space.code(), argument], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .and_then(|rows| rows.collect())
            .map_err(StoreError::from_sql)?;
        // A damaged record is useless, but must not hide the readable ones.
        Ok(rows
            .into_iter()
            .filter_map(|(key, sealed)| {
                let value = self.open_record(space, &key, &sealed).ok()?;
                Some((key, value))
            })
            .collect())
    }

    fn open_record(
        &self,
        space: Space,
        key: &[u8],
        sealed: &[u8],
    ) -> Result<SecretBytes, StoreError> {
        open(&self.keys.content, &aad(space, key), sealed)
            .map(|plain| SecretBytes::new(plain.to_vec()))
    }

    /// Removes the records whose time ran out at `now_ms`; returns how many.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn purge_records(&mut self, now_ms: u64) -> Result<usize, StoreError> {
        let purged = self
            .conn
            .execute(
                "DELETE FROM sync_records WHERE until IS NOT NULL AND until <= ?1",
                params![to_i64(now_ms)?],
            )
            .map_err(StoreError::from_sql)?;
        self.purge_if(purged > 0);
        Ok(purged)
    }

    /// Removes every sync record (when this device leaves sync).
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn clear_records(&mut self) -> Result<(), StoreError> {
        self.conn
            .execute("DELETE FROM sync_records", [])
            .map_err(StoreError::from_sql)?;
        self.purge_if(true);
        Ok(())
    }
}
