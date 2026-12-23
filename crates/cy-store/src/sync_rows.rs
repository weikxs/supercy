//! Reading the sync columns of items, without opening their content.

use std::collections::BTreeSet;

use cy_model::{Fingerprint, Hlc, ItemId};
use rusqlite::{OptionalExtension, Row, params};

use crate::crypto::open;
use crate::keys::Keys;
use crate::sync::{author_aad, hidden_by_aad};
use crate::{Store, StoreError};

/// The sync columns of one item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyncRow {
    /// The item.
    pub id: ItemId,
    /// Its fingerprint under this history's key.
    pub fingerprint: Fingerprint,
    /// Its last use.
    pub last_used: Hlc,
    /// Whether it is pinned.
    pub pinned: bool,
    /// Its newest tombstone.
    pub deleted_at: Option<Hlc>,
    /// When it was last pinned or unpinned (the stamp of its pin register).
    pub pin_at: Option<Hlc>,
    /// Soft-deleted: restorable until then (milliseconds since the Unix epoch).
    pub hidden_until_ms: Option<u64>,
    /// The device whose operation soft-deleted it; `None` for this device or when it is shown.
    pub hidden_by: Option<[u8; 32]>,
    /// Whether it is never synced.
    pub never_sync: bool,
    /// The device it came from; `None` for this device.
    pub author: Option<[u8; 32]>,
}

/// A soft-deleted item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HiddenRow {
    /// The item.
    pub id: ItemId,
    /// Restorable until then (milliseconds since the Unix epoch).
    pub until_ms: u64,
    /// The device whose operation deleted it; `None` for this device.
    pub by: Option<[u8; 32]>,
}

const SYNC_COLUMNS: &str = "id, fingerprint, last_used, pinned, deleted_at, pin_at, hidden_until, \
                            never_sync, author, hidden_by";

fn hlc(bytes: Option<Vec<u8>>) -> Result<Option<Hlc>, StoreError> {
    bytes
        .map(|bytes| Hlc::from_bytes(&bytes).ok_or(StoreError::Corrupt))
        .transpose()
}

fn millis(value: Option<i64>) -> Result<Option<u64>, StoreError> {
    value
        .map(|at| u64::try_from(at).map_err(|_| StoreError::Corrupt))
        .transpose()
}

fn device(
    keys: &Keys,
    aad: &[u8],
    sealed: Option<Vec<u8>>,
) -> Result<Option<[u8; 32]>, StoreError> {
    sealed
        .map(|sealed| {
            let plain = open(&keys.content, aad, &sealed)?;
            <[u8; 32]>::try_from(plain.as_slice()).map_err(|_| StoreError::Corrupt)
        })
        .transpose()
}

fn read_row(row: &Row<'_>, keys: &Keys) -> Result<SyncRow, StoreError> {
    let get = |at: usize| {
        row.get::<_, Option<Vec<u8>>>(at)
            .map_err(StoreError::from_sql)
    };
    let id = ItemId::from_slice(&get(0)?.ok_or(StoreError::Corrupt)?)
        .map_err(|_| StoreError::Corrupt)?;
    let fingerprint = <[u8; 32]>::try_from(get(1)?.ok_or(StoreError::Corrupt)?.as_slice())
        .map_err(|_| StoreError::Corrupt)?;
    Ok(SyncRow {
        id,
        fingerprint: Fingerprint(fingerprint),
        last_used: hlc(get(2)?)?.ok_or(StoreError::Corrupt)?,
        pinned: row.get(3).map_err(StoreError::from_sql)?,
        deleted_at: hlc(get(4)?)?,
        pin_at: hlc(get(5)?)?,
        hidden_until_ms: millis(row.get(6).map_err(StoreError::from_sql)?)?,
        never_sync: row.get(7).map_err(StoreError::from_sql)?,
        author: device(keys, &author_aad(id), get(8)?)?,
        hidden_by: device(keys, &hidden_by_aad(id), get(9)?)?,
    })
}

impl Store {
    /// The sync columns of item `id`, soft-deleted or not.
    ///
    /// # Errors
    ///
    /// Database failures, [`StoreError::Corrupt`] or [`StoreError::Unseal`] for a damaged row.
    pub fn sync_row(&self, id: ItemId) -> Result<Option<SyncRow>, StoreError> {
        self.one_row("id", id.as_bytes())
    }

    /// The sync columns of the item with `fingerprint`, soft-deleted or not.
    ///
    /// # Errors
    ///
    /// Database failures, [`StoreError::Corrupt`] or [`StoreError::Unseal`] for a damaged row.
    pub fn sync_row_by_fingerprint(
        &self,
        fingerprint: &Fingerprint,
    ) -> Result<Option<SyncRow>, StoreError> {
        self.one_row("fingerprint", &fingerprint.0)
    }

    fn one_row(&self, column: &str, value: &[u8]) -> Result<Option<SyncRow>, StoreError> {
        let sql = format!("SELECT {SYNC_COLUMNS} FROM items WHERE {column} = ?1");
        self.conn
            .query_row(&sql, params![value], |row| Ok(read_row(row, &self.keys)))
            .optional()
            .map_err(StoreError::from_sql)?
            .transpose()
    }

    /// The sync columns of every item, soft-deleted ones included. Damaged rows are left out
    /// (the history counts them as unreadable when it opens), so one of them never stops a
    /// clear of the others.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn sync_rows(&self) -> Result<Vec<SyncRow>, StoreError> {
        let sql = format!("SELECT {SYNC_COLUMNS} FROM items");
        let mut statement = self.conn.prepare(&sql).map_err(StoreError::from_sql)?;
        let mut rows = statement.query([]).map_err(StoreError::from_sql)?;
        let mut out = Vec::new();
        while let Some(row) = rows.next().map_err(StoreError::from_sql)? {
            if let Ok(read) = read_row(row, &self.keys) {
                out.push(read);
            }
        }
        Ok(out)
    }

    /// The soft-deleted items, the soonest purged first.
    ///
    /// # Errors
    ///
    /// Database failures, [`StoreError::Corrupt`] or [`StoreError::Unseal`] for a damaged row.
    pub fn hidden_rows(&self) -> Result<Vec<HiddenRow>, StoreError> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT id, hidden_until, hidden_by FROM items WHERE hidden_until IS NOT NULL
                 ORDER BY hidden_until",
            )
            .map_err(StoreError::from_sql)?;
        let raw: Vec<(Vec<u8>, i64, Option<Vec<u8>>)> = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .and_then(|rows| rows.collect())
            .map_err(StoreError::from_sql)?;
        raw.into_iter()
            .map(|(id, until, by)| {
                let id = ItemId::from_slice(&id).map_err(|_| StoreError::Corrupt)?;
                Ok(HiddenRow {
                    id,
                    until_ms: u64::try_from(until).map_err(|_| StoreError::Corrupt)?,
                    by: device(&self.keys, &hidden_by_aad(id), by)?,
                })
            })
            .collect()
    }

    /// The ids of the soft-deleted items, the soonest purged first (the order of
    /// [`Store::hidden_rows`]), without reading anything sealed.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn hidden_ids(&self) -> Result<Vec<ItemId>, StoreError> {
        crate::store::select_ids(
            &self.conn,
            "SELECT id FROM items WHERE hidden_until IS NOT NULL ORDER BY hidden_until",
            [],
        )
    }

    /// Which of `ids` are items marked never-sync, each looked up by its key (unknown ids are
    /// not).
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn never_sync_among(
        &self,
        ids: impl IntoIterator<Item = ItemId>,
    ) -> Result<BTreeSet<ItemId>, StoreError> {
        let mut statement = self
            .conn
            .prepare_cached("SELECT never_sync FROM items WHERE id = ?1")
            .map_err(StoreError::from_sql)?;
        let mut out = BTreeSet::new();
        for id in ids {
            let never_sync: Option<bool> = statement
                .query_row(params![id.as_bytes().as_slice()], |row| row.get(0))
                .optional()
                .map_err(StoreError::from_sql)?;
            if never_sync == Some(true) {
                out.insert(id);
            }
        }
        Ok(out)
    }

    /// The items marked never-sync. A test helper.
    ///
    /// # Errors
    ///
    /// Database failures.
    #[doc(hidden)]
    pub fn never_sync_ids(&self) -> Result<Vec<ItemId>, StoreError> {
        crate::store::select_ids(&self.conn, "SELECT id FROM items WHERE never_sync = 1", [])
    }

    /// How many shown, unpinned items were copied on this device (the ones the limits can push
    /// out).
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn own_shown_count(&self) -> Result<u64, StoreError> {
        let count: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM items WHERE remote = 0 AND pinned = 0 AND hidden_until IS NULL",
                [],
                |row| row.get(0),
            )
            .map_err(StoreError::from_sql)?;
        u64::try_from(count).map_err(|_| StoreError::Corrupt)
    }
}
