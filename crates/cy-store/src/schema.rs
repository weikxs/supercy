//! Schema and migrations. The version lives in SQLite's `user_version`.

use rusqlite::Connection;

use crate::StoreError;
use crate::keys::Keys;

/// The newest schema this build reads and writes.
pub const SCHEMA_VERSION: i64 = 8;

/// The version that rebuilt the items table and added the summaries.
const LAYOUT_VERSION: i64 = 8;

/// Migration `n` (0-based) moves the schema from version `n` to `n + 1`.
const MIGRATIONS: &[&str] = &[V1, V2, V3, V4, V5, V6, V7, V8];

const V1: &str = "
CREATE TABLE items (
    id           BLOB PRIMARY KEY NOT NULL,
    fingerprint  BLOB NOT NULL,
    kind         INTEGER NOT NULL,
    first_copied INTEGER NOT NULL,
    last_used    BLOB NOT NULL,
    pinned       INTEGER NOT NULL,
    pinned_at    BLOB,
    expires_at   INTEGER,
    origin       BLOB NOT NULL,
    size         INTEGER NOT NULL,
    body         BLOB NOT NULL
) STRICT;
CREATE UNIQUE INDEX items_fingerprint ON items(fingerprint);
CREATE INDEX items_order ON items(pinned, last_used);
CREATE INDEX items_expiry ON items(expires_at) WHERE expires_at IS NOT NULL;
";

/// Version 2: sealed key-value records (settings, device tag), and an expiry index that matches
/// the expiry queries exactly, so finding due items never scans the history.
const V2: &str = "
CREATE TABLE meta (
    key   TEXT PRIMARY KEY NOT NULL,
    value BLOB NOT NULL
) STRICT;
DROP INDEX items_expiry;
CREATE INDEX items_expiry ON items(expires_at) WHERE expires_at IS NOT NULL AND pinned = 0;
";

/// Version 3: how often each item was copied (for sorting) and the letter keys of pinned items.
const V3: &str = "
ALTER TABLE items ADD COLUMN copy_count INTEGER NOT NULL DEFAULT 1;
ALTER TABLE items ADD COLUMN pin_key TEXT;
CREATE UNIQUE INDEX items_pin_key ON items(pin_key) WHERE pin_key IS NOT NULL;
";

/// Version 4: a small sealed thumbnail per image item, for the history list.
const V4: &str = "ALTER TABLE items ADD COLUMN thumb BLOB;";

/// Version 5: the sealed annotation source of an edited image, so the editor can reopen it.
const V5: &str = "ALTER TABLE items ADD COLUMN annotation BLOB;";

/// Version 6: history sync. Per item: whether it is never synced (fixed when it is created; items
/// from before sync never are), whether it came from another device and which one (sealed), its
/// newest tombstone and pin stamp, and a soft delete (hidden until a time, by a device, sealed).
/// Sealed sync records (aliases, pending facts, tombstones, eviction markers, this device's
/// operation log, receive cursors, catch-up allowances) live in `sync_records`, keyed by a keyed
/// hash so no item or device id is stored in the clear.
const V6: &str = "
ALTER TABLE items ADD COLUMN never_sync INTEGER NOT NULL DEFAULT 1;
ALTER TABLE items ADD COLUMN remote INTEGER NOT NULL DEFAULT 0;
ALTER TABLE items ADD COLUMN author BLOB;
ALTER TABLE items ADD COLUMN deleted_at BLOB;
ALTER TABLE items ADD COLUMN pin_at BLOB;
ALTER TABLE items ADD COLUMN hidden_until INTEGER;
ALTER TABLE items ADD COLUMN hidden_by BLOB;
UPDATE items SET pin_at = pinned_at WHERE pinned_at IS NOT NULL;
CREATE INDEX items_hidden ON items(hidden_until) WHERE hidden_until IS NOT NULL;
CREATE TABLE sync_records (
    space INTEGER NOT NULL,
    key   BLOB NOT NULL,
    link  BLOB,
    until INTEGER,
    value BLOB NOT NULL,
    PRIMARY KEY (space, key)
) STRICT;
CREATE INDEX sync_records_link ON sync_records(space, link) WHERE link IS NOT NULL;
CREATE INDEX sync_records_until ON sync_records(until) WHERE until IS NOT NULL;
";

/// Version 7: the two queries that enforce the limits after every save read only these partial
/// indexes. Without them each save read every unpinned row, past its sealed body to the columns
/// added in version 6, which grew with the history (about 9 ms per query at 10 000 items). `kind
/// = 4` is the image kind ([`cy_model::RepKind::Image`]); a test checks the code.
const V7: &str = "
CREATE INDEX items_kept ON items(last_used, id, remote)
    WHERE pinned = 0 AND hidden_until IS NULL;
CREATE INDEX items_kept_images ON items(last_used, id, size, remote)
    WHERE pinned = 0 AND hidden_until IS NULL AND kind = 4;
";

/// Version 8: every small column before the sealed body, so reading one never follows the body's
/// overflow pages; thumbnails and annotation sources in tables of their own (the same sealed
/// values, bound to the item id only), removed with their item by a trigger; and a sealed
/// summary per item (filled from the bodies by [`crate::listing::fill`] in the same transaction)
/// so opening the history reads no body. The table is rebuilt the way SQLite documents for
/// changes `ALTER TABLE` cannot make: new table, copy, drop, rename, indexes again.
const V8: &str = "
CREATE TABLE item_thumbs (
    id     BLOB PRIMARY KEY NOT NULL,
    sealed BLOB NOT NULL
) STRICT;
CREATE TABLE item_annotations (
    id     BLOB PRIMARY KEY NOT NULL,
    sealed BLOB NOT NULL
) STRICT;
INSERT INTO item_thumbs (id, sealed) SELECT id, thumb FROM items WHERE thumb IS NOT NULL;
INSERT INTO item_annotations (id, sealed)
    SELECT id, annotation FROM items WHERE annotation IS NOT NULL;
CREATE TABLE items_v8 (
    id           BLOB PRIMARY KEY NOT NULL,
    fingerprint  BLOB NOT NULL,
    kind         INTEGER NOT NULL,
    first_copied INTEGER NOT NULL,
    last_used    BLOB NOT NULL,
    pinned       INTEGER NOT NULL,
    pinned_at    BLOB,
    expires_at   INTEGER,
    origin       BLOB NOT NULL,
    size         INTEGER NOT NULL,
    copy_count   INTEGER NOT NULL DEFAULT 1,
    pin_key      TEXT,
    never_sync   INTEGER NOT NULL DEFAULT 1,
    remote       INTEGER NOT NULL DEFAULT 0,
    author       BLOB,
    deleted_at   BLOB,
    pin_at       BLOB,
    hidden_until INTEGER,
    hidden_by    BLOB,
    summary      BLOB,
    body         BLOB NOT NULL
) STRICT;
INSERT INTO items_v8 (id, fingerprint, kind, first_copied, last_used, pinned, pinned_at,
        expires_at, origin, size, copy_count, pin_key, never_sync, remote, author, deleted_at,
        pin_at, hidden_until, hidden_by, body)
    SELECT id, fingerprint, kind, first_copied, last_used, pinned, pinned_at, expires_at, origin,
        size, copy_count, pin_key, never_sync, remote, author, deleted_at, pin_at, hidden_until,
        hidden_by, body
    FROM items;
DROP TABLE items;
ALTER TABLE items_v8 RENAME TO items;
CREATE UNIQUE INDEX items_fingerprint ON items(fingerprint);
CREATE INDEX items_order ON items(pinned, last_used);
CREATE INDEX items_expiry ON items(expires_at) WHERE expires_at IS NOT NULL AND pinned = 0;
CREATE UNIQUE INDEX items_pin_key ON items(pin_key) WHERE pin_key IS NOT NULL;
CREATE INDEX items_hidden ON items(hidden_until) WHERE hidden_until IS NOT NULL;
CREATE INDEX items_kept ON items(last_used, id, remote)
    WHERE pinned = 0 AND hidden_until IS NULL;
CREATE INDEX items_kept_images ON items(last_used, id, size, remote)
    WHERE pinned = 0 AND hidden_until IS NULL AND kind = 4;
CREATE TRIGGER items_side_rows AFTER DELETE ON items BEGIN
    DELETE FROM item_thumbs WHERE id = old.id;
    DELETE FROM item_annotations WHERE id = old.id;
END;
";

/// The schema version stored in the database.
pub(crate) fn version(conn: &Connection) -> Result<i64, StoreError> {
    conn.pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(StoreError::from_sql)
}

/// Brings the schema to [`SCHEMA_VERSION`], one transaction per step. A newer database is left
/// untouched. Returns whether the items table was rebuilt for version 8 (the caller then
/// compacts the file).
pub(crate) fn migrate(conn: &mut Connection, keys: &Keys) -> Result<bool, StoreError> {
    let current = version(conn)?;
    if current > SCHEMA_VERSION {
        return Err(StoreError::TooNew {
            found: current,
            supported: SCHEMA_VERSION,
        });
    }
    let done = usize::try_from(current).map_err(|_| StoreError::Corrupt)?;
    for (step, sql) in MIGRATIONS.iter().enumerate().skip(done) {
        let tx = conn.transaction().map_err(StoreError::from_sql)?;
        tx.execute_batch(sql).map_err(StoreError::from_sql)?;
        let reached = i64::try_from(step + 1).map_err(|_| StoreError::Corrupt)?;
        if reached == LAYOUT_VERSION {
            crate::listing::fill(&tx, keys)?;
        }
        tx.pragma_update(None, "user_version", reached)
            .map_err(StoreError::from_sql)?;
        tx.commit().map_err(StoreError::from_sql)?;
    }
    Ok(current > 0 && current < LAYOUT_VERSION)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_version_has_a_migration() {
        assert_eq!(i64::try_from(MIGRATIONS.len()).unwrap(), SCHEMA_VERSION);
    }

    #[test]
    fn the_image_index_uses_the_image_kind() {
        assert_eq!(cy_model::RepKind::Image.code(), 4);
        assert!(V7.contains("kind = 4"));
        assert!(V8.contains("kind = 4"));
    }
}
