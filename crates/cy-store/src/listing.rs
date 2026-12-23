//! List entries: what the history list and the search index need of each item, read without
//! opening its body. The sealed part (search text, preview, source app, image size, flags) is a
//! small record in the `summary` column, written with the body and stored before it, so reading
//! it never touches the body's pages.

use ciborium::from_reader;
use cy_model::{
    Hlc, ItemId, RepKind, Representation, SecretString, SensitiveReason, SourceApp, image_size,
    preview_text, primary_rep,
};
use rusqlite::{Connection, Row, params};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::codec::{MAX_BODY_BYTES, decode, encode_zeroizing};
use crate::crypto::{open, seal};
use crate::keys::Keys;
use crate::rows::{body_aad, read_pin_key, to_u64};
use crate::{Store, StoreError};

/// One item as the history list shows it and the search index reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListEntry {
    /// The item.
    pub id: ItemId,
    /// Kind of its primary representation.
    pub kind: RepKind,
    /// Whether it is pinned.
    pub pinned: bool,
    /// The letter key of a pinned item.
    pub pin_key: Option<char>,
    /// When `pinned` last changed.
    pub pinned_at: Option<Hlc>,
    /// Its last use.
    pub last_used: Hlc,
    /// When it was first copied (milliseconds since the Unix epoch).
    pub first_copied_ms: u64,
    /// How many times it was copied.
    pub copy_count: u32,
    /// Bytes of content held by all its representations.
    pub size_bytes: u64,
    /// When a sensitive item expires.
    pub sensitive_until_ms: Option<u64>,
    /// Whether text was cut to the limit.
    pub truncated: bool,
    /// The app it was copied from.
    pub source: Option<SourceApp>,
    /// Width and height of its first image, if it has one.
    pub image_size: Option<(u32, u32)>,
    /// [`cy_model::preview_text`] of its content.
    pub preview: String,
    /// [`cy_search::index_input`] of its primary representation's search text: the index entry
    /// built from it is the one built from the whole text.
    pub search_text: SecretString,
}

/// The sealed fields, borrowed for encoding.
#[derive(Serialize)]
struct SummaryRef<'a> {
    text: &'a str,
    preview: &'a str,
    source: Option<&'a SourceApp>,
    image_size: Option<(u32, u32)>,
    truncated: bool,
    sensitive: bool,
}

/// The sealed fields, decoded.
#[derive(Deserialize)]
struct Summary {
    text: String,
    preview: String,
    source: Option<SourceApp>,
    image_size: Option<(u32, u32)>,
    truncated: bool,
    sensitive: bool,
}

/// Associated data: the item id and a fixed tag, so a summary cannot move to another item or be
/// mistaken for a body, a thumbnail or an annotation.
fn aad(id: ItemId) -> Vec<u8> {
    [id.as_bytes().as_slice(), b"\0supercy-summary-v1"].concat()
}

/// The sealed summary of an item with this id and content.
pub(crate) fn seal_summary(
    keys: &Keys,
    id: ItemId,
    reps: &[Representation],
    source: Option<&SourceApp>,
    truncated: bool,
    sensitive: Option<SensitiveReason>,
) -> Result<Vec<u8>, StoreError> {
    let text = Zeroizing::new(
        primary_rep(reps)
            .map(|rep| cy_search::index_input(&rep.search_text()))
            .unwrap_or_default(),
    );
    let preview = Zeroizing::new(preview_text(reps));
    let encoded = encode_zeroizing(&SummaryRef {
        text: &text,
        preview: &preview,
        source,
        image_size: image_size(reps),
        truncated,
        sensitive: sensitive.is_some(),
    })?;
    seal(&keys.content, &aad(id), &encoded)
}

/// Columns read by [`read_entry`], in order. All of them come before the body.
const ENTRY_COLUMNS: &str = "id, fingerprint, kind, first_copied, last_used, pinned, pinned_at, \
                             expires_at, origin, size, copy_count, pin_key, summary";

/// Reads one row selected with [`ENTRY_COLUMNS`]. The outer error is a database failure; the
/// inner one marks a row that cannot be read by its id.
fn read_entry(row: &Row<'_>, keys: &Keys) -> Result<Result<ListEntry, ItemId>, StoreError> {
    let id_bytes: Vec<u8> = row.get(0).map_err(StoreError::from_sql)?;
    let id = ItemId::from_slice(&id_bytes).map_err(|_| StoreError::Corrupt)?;
    Ok(decode_entry(row, keys, id).map_err(|_| id))
}

/// The same checks as reading the whole item, on the same columns, so a row is listed exactly
/// when it was listed before.
fn decode_entry(row: &Row<'_>, keys: &Keys, id: ItemId) -> Result<ListEntry, StoreError> {
    let get_blob = |at: usize| row.get::<_, Vec<u8>>(at).map_err(StoreError::from_sql);
    let fingerprint = get_blob(1)?;
    let origin = get_blob(8)?;
    if fingerprint.len() != 32 || origin.len() != 8 {
        return Err(StoreError::Corrupt);
    }
    let kind: i64 = row.get(2).map_err(StoreError::from_sql)?;
    let kind = u8::try_from(kind)
        .ok()
        .and_then(RepKind::from_code)
        .ok_or(StoreError::Corrupt)?;
    let last_used = Hlc::from_bytes(&get_blob(4)?).ok_or(StoreError::Corrupt)?;
    let pinned_at: Option<Vec<u8>> = row.get(6).map_err(StoreError::from_sql)?;
    let pinned_at = pinned_at
        .map(|b| Hlc::from_bytes(&b).ok_or(StoreError::Corrupt))
        .transpose()?;
    let expires_at: Option<i64> = row.get(7).map_err(StoreError::from_sql)?;
    let sealed: Option<Vec<u8>> = row.get(12).map_err(StoreError::from_sql)?;
    let plaintext = open(&keys.content, &aad(id), &sealed.ok_or(StoreError::Corrupt)?)?;
    if plaintext.len() > MAX_BODY_BYTES {
        return Err(StoreError::Corrupt);
    }
    let summary: Summary = from_reader(plaintext.as_slice()).map_err(|_| StoreError::Corrupt)?;
    let sensitive_until_ms = match (expires_at, summary.sensitive) {
        (Some(at), true) => Some(to_u64(at)?),
        (None, false) => None,
        _ => return Err(StoreError::Corrupt),
    };
    Ok(ListEntry {
        id,
        kind,
        pinned: row.get(5).map_err(StoreError::from_sql)?,
        pin_key: read_pin_key(row.get(11).map_err(StoreError::from_sql)?)?,
        pinned_at,
        last_used,
        first_copied_ms: to_u64(row.get(3).map_err(StoreError::from_sql)?)?,
        copy_count: row.get(10).map_err(StoreError::from_sql)?,
        size_bytes: to_u64(row.get(9).map_err(StoreError::from_sql)?)?,
        sensitive_until_ms,
        truncated: summary.truncated,
        source: summary.source,
        image_size: summary.image_size,
        preview: summary.preview,
        search_text: SecretString::new(summary.text),
    })
}

impl Store {
    /// Calls `visit` for every shown item in list order (the order of [`Store::for_each`]) with
    /// its list entry, reading only the small columns and the sealed summary, never the body.
    /// Rows that cannot be read arrive as `Err(id)`; a row whose id itself is damaged has
    /// nothing to name it by and is skipped, so one damaged row never stops the others.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn for_each_entry(
        &self,
        mut visit: impl FnMut(Result<ListEntry, ItemId>),
    ) -> Result<(), StoreError> {
        let sql = format!(
            "SELECT {ENTRY_COLUMNS} FROM items WHERE hidden_until IS NULL
             ORDER BY pinned DESC, last_used DESC"
        );
        let mut statement = self.conn.prepare(&sql).map_err(StoreError::from_sql)?;
        let mut rows = statement.query([]).map_err(StoreError::from_sql)?;
        while let Some(row) = rows.next().map_err(StoreError::from_sql)? {
            if let Ok(read) = read_entry(row, &self.keys) {
                visit(read);
            }
        }
        Ok(())
    }
}

/// Writes the summary of every row from its body (schema version 8). A row whose body cannot be
/// read keeps no summary and stays unreadable, as it was.
pub(crate) fn fill(conn: &Connection, keys: &Keys) -> Result<(), StoreError> {
    let ids = crate::store::select_ids(conn, "SELECT id FROM items", [])?;
    let mut read = conn
        .prepare("SELECT body FROM items WHERE id = ?1")
        .map_err(StoreError::from_sql)?;
    let mut write = conn
        .prepare("UPDATE items SET summary = ?1 WHERE id = ?2")
        .map_err(StoreError::from_sql)?;
    for id in ids {
        let key = id.as_bytes();
        let sealed: Vec<u8> = read
            .query_row(params![key.as_slice()], |row| row.get(0))
            .map_err(StoreError::from_sql)?;
        let Ok(summary) = summary_from_body(keys, id, &sealed) else {
            continue;
        };
        write
            .execute(params![summary, key.as_slice()])
            .map_err(StoreError::from_sql)?;
    }
    Ok(())
}

fn summary_from_body(keys: &Keys, id: ItemId, sealed: &[u8]) -> Result<Vec<u8>, StoreError> {
    let plaintext = open(&keys.content, &body_aad(id), sealed)?;
    let body = decode(&plaintext)?;
    seal_summary(
        keys,
        id,
        &body.reps,
        body.source.as_ref(),
        body.truncated,
        body.sensitive,
    )
}
