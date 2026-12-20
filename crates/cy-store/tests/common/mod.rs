//! Taking a database back to older schema versions, so the tests can run the old migrations.

/// Takes a database back from version 8 to version 7: the items table gets its version 7 layout
/// again (thumbnails and annotation sources back in their columns, after the body; no summary).
pub const UNDO_V8: &str = "
DROP TRIGGER items_side_rows;
CREATE TABLE items_v7 (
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
    body         BLOB NOT NULL,
    copy_count   INTEGER NOT NULL DEFAULT 1,
    pin_key      TEXT,
    thumb        BLOB,
    annotation   BLOB,
    never_sync   INTEGER NOT NULL DEFAULT 1,
    remote       INTEGER NOT NULL DEFAULT 0,
    author       BLOB,
    deleted_at   BLOB,
    pin_at       BLOB,
    hidden_until INTEGER,
    hidden_by    BLOB
) STRICT;
INSERT INTO items_v7
    SELECT id, fingerprint, kind, first_copied, last_used, pinned, pinned_at, expires_at, origin,
        size, body, copy_count, pin_key,
        (SELECT sealed FROM item_thumbs t WHERE t.id = items.id),
        (SELECT sealed FROM item_annotations a WHERE a.id = items.id),
        never_sync, remote, author, deleted_at, pin_at, hidden_until, hidden_by
    FROM items;
DROP TABLE items;
DROP TABLE item_thumbs;
DROP TABLE item_annotations;
ALTER TABLE items_v7 RENAME TO items;
CREATE UNIQUE INDEX items_fingerprint ON items(fingerprint);
CREATE INDEX items_order ON items(pinned, last_used);
CREATE INDEX items_expiry ON items(expires_at) WHERE expires_at IS NOT NULL AND pinned = 0;
CREATE UNIQUE INDEX items_pin_key ON items(pin_key) WHERE pin_key IS NOT NULL;
CREATE INDEX items_hidden ON items(hidden_until) WHERE hidden_until IS NOT NULL;
CREATE INDEX items_kept ON items(last_used, id, remote)
    WHERE pinned = 0 AND hidden_until IS NULL;
CREATE INDEX items_kept_images ON items(last_used, id, size, remote)
    WHERE pinned = 0 AND hidden_until IS NULL AND kind = 4;
PRAGMA user_version = 7;
";

/// Takes a database back from version 7 to version 6 (the partial indexes go).
pub const UNDO_V7: &str =
    "DROP INDEX items_kept; DROP INDEX items_kept_images; PRAGMA user_version = 6;";

/// Takes a database back from version 6 to version 5 (the sync columns and records go). Runs
/// after [`UNDO_V8`] and [`UNDO_V7`].
pub const UNDO_V6: &str = "DROP INDEX items_hidden; DROP TABLE sync_records;
    ALTER TABLE items DROP COLUMN never_sync; ALTER TABLE items DROP COLUMN remote;
    ALTER TABLE items DROP COLUMN author; ALTER TABLE items DROP COLUMN deleted_at;
    ALTER TABLE items DROP COLUMN pin_at; ALTER TABLE items DROP COLUMN hidden_until;
    ALTER TABLE items DROP COLUMN hidden_by; PRAGMA user_version = 5;";

/// Takes the database at `path` (closed) back from version 8 to `version` (5, 6 or 7).
pub fn undo_to(path: &std::path::Path, version: i64) {
    let raw = rusqlite::Connection::open(path).unwrap();
    raw.execute_batch(UNDO_V8).unwrap();
    if version <= 6 {
        raw.execute_batch(UNDO_V7).unwrap();
    }
    if version <= 5 {
        raw.execute_batch(UNDO_V6).unwrap();
    }
}
