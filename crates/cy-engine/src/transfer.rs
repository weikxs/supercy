//! Pinned items to and from a file, to keep them or move them to another Mac.
//!
//! The file is JSON (`supercy-pins`, version 2) and NOT encrypted: the shell says so before
//! exporting. Images and RTF are base64. Only pinned items are written; their order and letter
//! keys come back on import, except a letter another pinned item already uses.
//!
//! Version 2 adds the `sensitive` reason of an entry; version 1 files are still read. Imported
//! content goes through the same checks as a copy: entries matching an ignore pattern are
//! skipped, and content the file marks sensitive, or that looks sensitive, is stored sensitive,
//! so it is never synced.

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use cy_filter::{FilterPolicy, MAX_FILES, detect_sensitive};
use cy_model::{
    Fingerprint, ImageFormat, Item, ItemId, Representation, SecretBytes, SecretString,
    SensitiveReason, Sensitivity,
};
use serde::{Deserialize, Serialize};

use crate::persist::new_id;
use crate::screenshot::has_signature;
use crate::{Engine, EngineError, MAX_SCREENSHOT_BYTES};

/// The `format` field of a pins file.
pub(crate) const PINS_FORMAT: &str = "supercy-pins";
/// The newest pins file version this build reads and the one it writes.
pub(crate) const PINS_VERSION: u32 = 2;
/// Largest pins file read, in bytes.
pub(crate) const MAX_PINS_FILE_BYTES: u64 = 256 << 20;
/// Most entries read from a pins file: as many as the history can hold.
pub(crate) const MAX_PINS_ENTRIES: usize = cy_store::MAX_ITEMS;
/// Largest base64 field decoded, in characters: the size of the largest image an import keeps.
/// Larger content is skipped without being decoded.
const MAX_ENCODED_CHARS: usize = MAX_SCREENSHOT_BYTES / 3 * 4 + 4;

/// What an import did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PinsImport {
    /// New pinned items.
    pub added: usize,
    /// Items already in the history, now pinned.
    pub pinned_existing: usize,
    /// Items that were pinned already.
    pub already_pinned: usize,
    /// Entries without content, or with content above the limits.
    pub skipped: usize,
}

#[derive(Serialize, Deserialize)]
struct PinsFile {
    format: String,
    version: u32,
    items: Vec<PinnedEntry>,
}

#[derive(Serialize, Deserialize)]
struct PinnedEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<char>,
    /// Why the item was sensitive where it was exported (version 2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sensitive: Option<SensitiveReason>,
    content: Vec<Content>,
}

/// One form of an item, as written to the file.
#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Content {
    Text {
        text: String,
    },
    RichText {
        plain: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        html: Option<String>,
        /// Base64.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rtf: Option<String>,
    },
    Url {
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
    },
    Image {
        format: ImageName,
        width: u32,
        height: u32,
        /// Base64.
        data: String,
    },
    Files {
        names: Vec<String>,
    },
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ImageName {
    Png,
    Tiff,
    Jpeg,
    Gif,
}

impl From<ImageFormat> for ImageName {
    fn from(format: ImageFormat) -> Self {
        match format {
            ImageFormat::Png => Self::Png,
            ImageFormat::Tiff => Self::Tiff,
            ImageFormat::Jpeg => Self::Jpeg,
            ImageFormat::Gif => Self::Gif,
        }
    }
}

impl From<ImageName> for ImageFormat {
    fn from(name: ImageName) -> Self {
        match name {
            ImageName::Png => Self::Png,
            ImageName::Tiff => Self::Tiff,
            ImageName::Jpeg => Self::Jpeg,
            ImageName::Gif => Self::Gif,
        }
    }
}

impl Content {
    fn of(rep: &Representation) -> Self {
        match rep {
            Representation::PlainText(text) => Self::Text {
                text: text.expose().to_owned(),
            },
            Representation::RichText { rtf, html, plain } => Self::RichText {
                plain: plain.expose().to_owned(),
                html: html.as_ref().map(|h| h.expose().to_owned()),
                rtf: rtf.as_ref().map(|r| BASE64.encode(r.expose())),
            },
            Representation::Url { url, title } => Self::Url {
                url: url.expose().to_owned(),
                title: title.as_ref().map(|t| t.expose().to_owned()),
            },
            Representation::Image {
                format,
                width,
                height,
                bytes,
            } => Self::Image {
                format: (*format).into(),
                width: *width,
                height: *height,
                data: BASE64.encode(bytes.expose()),
            },
            Representation::FileRef { names } => Self::Files {
                names: names.clone(),
            },
        }
    }

    /// Whether a base64 field is too large to keep, so it is not decoded.
    fn is_oversized(&self) -> bool {
        let too_long = |data: &str| data.len() > MAX_ENCODED_CHARS;
        match self {
            Self::RichText { rtf, .. } => rtf.as_deref().is_some_and(too_long),
            Self::Image { data, .. } => too_long(data),
            Self::Text { .. } | Self::Url { .. } | Self::Files { .. } => false,
        }
    }

    fn into_rep(self) -> Result<Representation, EngineError> {
        let decode = |data: &str| {
            BASE64
                .decode(data)
                .map(SecretBytes::new)
                .map_err(|_| EngineError::InvalidPinsFile)
        };
        Ok(match self {
            Self::Text { text } => Representation::PlainText(SecretString::new(text)),
            Self::RichText { plain, html, rtf } => Representation::RichText {
                rtf: rtf.as_deref().map(decode).transpose()?,
                html: html.map(SecretString::new),
                plain: SecretString::new(plain),
            },
            Self::Url { url, title } => Representation::Url {
                url: SecretString::new(url),
                title: title.map(SecretString::new),
            },
            Self::Image {
                format,
                width,
                height,
                data,
            } => Representation::Image {
                format: format.into(),
                width,
                height,
                bytes: decode(&data)?,
            },
            Self::Files { names } => Representation::FileRef { names },
        })
    }
}

impl Engine {
    /// Writes the pinned items, in list order, to `path` (readable by this user only); returns
    /// how many were written. Items that can no longer be decrypted are left out; any other
    /// storage failure stops the export before the file is written.
    ///
    /// # Errors
    ///
    /// [`EngineError::File`] when the file cannot be written; storage failures.
    pub fn export_pins(&self, path: &Path) -> Result<usize, EngineError> {
        let mut items = Vec::new();
        for id in self.pinned_order() {
            let item = match self.store.get(id) {
                Ok(Some(item)) => item,
                // Gone since the list was read, or sealed with a lost key: nothing to export.
                Ok(None) | Err(cy_store::StoreError::Unseal) => continue,
                Err(error) => return Err(error.into()),
            };
            let sensitive = match item.sensitivity {
                Sensitivity::Sensitive { reason, .. } => Some(reason),
                Sensitivity::Normal => None,
            };
            items.push(PinnedEntry {
                key: item.pin_key,
                sensitive,
                content: item.reps.iter().map(Content::of).collect(),
            });
        }
        let count = items.len();
        let file = PinsFile {
            format: PINS_FORMAT.to_owned(),
            version: PINS_VERSION,
            items,
        };
        let json = serde_json::to_vec_pretty(&file).map_err(|_| EngineError::Internal)?;
        write_private(path, &json)?;
        Ok(count)
    }

    /// Reads pinned items from `path` and pins them here, after the pinned items already here
    /// and in the file's order. Content already in the history is pinned rather than added
    /// again (and shown again when it was deleted but is still restorable). The whole file is
    /// checked before anything changes; entries above the limits of the settings, or matching
    /// an ignore pattern, are skipped.
    ///
    /// # Errors
    ///
    /// [`EngineError::File`] when it cannot be read, [`EngineError::InvalidPinsFile`] when it
    /// is not a pins file this build reads (or is too large); storage failures.
    pub fn import_pins(&mut self, path: &Path, now_ms: u64) -> Result<PinsImport, EngineError> {
        let entries = read_pins_file(path)?;
        let mut report = PinsImport::default();
        let mut taken = self.taken_pin_keys();
        for entry in entries {
            let Some(entry) = entry.filter(|entry| self.importable(&entry.reps)) else {
                report.skipped += 1;
                continue;
            };
            self.import_one(entry, now_ms, &mut taken, &mut report)?;
        }
        Ok(report)
    }

    /// Whether imported `reps` pass the checks a copy passes: not empty, within the limits, and
    /// matching no ignore pattern.
    fn importable(&self, reps: &[Representation]) -> bool {
        !reps.is_empty()
            && within_limits(reps, &self.policy)
            && !reps
                .iter()
                .any(|rep| self.policy.ignore_patterns.is_match(&rep.search_text()))
    }

    /// The sensitivity of imported content: sensitive when the file says so or when it looks
    /// sensitive (with detection on), from `now_ms` like a copy.
    fn imported_sensitivity(&self, entry: &ImportEntry, now_ms: u64) -> Sensitivity {
        let detected = || {
            self.policy
                .detect_sensitive
                .then(|| {
                    entry
                        .reps
                        .iter()
                        .find_map(|rep| detect_sensitive(&rep.search_text()))
                })
                .flatten()
        };
        entry
            .sensitive
            .or_else(detected)
            .map_or(Sensitivity::Normal, |reason| Sensitivity::Sensitive {
                expires_at_ms: now_ms.saturating_add(self.policy.sensitive_ttl_ms),
                reason,
            })
    }

    fn import_one(
        &mut self,
        entry: ImportEntry,
        now_ms: u64,
        taken: &mut BTreeSet<char>,
        report: &mut PinsImport,
    ) -> Result<(), EngineError> {
        let fingerprint = Fingerprint::of(self.store.fingerprint_key(), &entry.reps)
            .ok_or(EngineError::Internal)?;
        let existing = match self.store.find_by_fingerprint(&fingerprint)? {
            // A row that can no longer be read is removed and replaced by the imported copy.
            Some(id) => self.readable_or_remove(id)?,
            None => None,
        };
        if let Some(item) = existing {
            return self.import_existing(&item, entry.key, now_ms, taken, report);
        }
        let sensitivity = self.imported_sensitivity(&entry, now_ms);
        let key = entry
            .key
            .filter(|k| !taken.contains(k))
            .or_else(|| first_free_key(taken));
        let at = self.stamp(now_ms);
        let item = Item {
            id: new_id()?,
            fingerprint,
            reps: entry.reps,
            source: None,
            origin: self.device(),
            first_copied_ms: now_ms,
            last_used: at,
            pinned: true,
            pinned_at: Some(at),
            sensitivity,
            truncated: false,
            copy_count: 1,
            pin_key: key,
        };
        self.persist(&item)?;
        // A sensitive item is created never-sync, like a sensitive copy.
        self.sync_created(&item, now_ms)?;
        self.sync_pinned(item.id, true, at)?;
        taken.extend(key);
        report.added += 1;
        Ok(())
    }

    /// Imports an entry whose content is already here as `item`: a soft-deleted item is shown
    /// again (it would be purged otherwise), then pinned, taking the file's letter when free.
    fn import_existing(
        &mut self,
        item: &Item,
        key: Option<char>,
        now_ms: u64,
        taken: &mut BTreeSet<char>,
        report: &mut PinsImport,
    ) -> Result<(), EngineError> {
        let was_hidden = self.hidden.contains_key(&item.id);
        if was_hidden {
            // A use shows a soft-deleted item again, here and on the other devices.
            self.mark_used(item.id, now_ms)?;
        }
        if item.pinned && !was_hidden {
            report.already_pinned += 1;
        } else {
            if !item.pinned {
                self.set_pinned(item.id, true, now_ms)?;
            }
            report.pinned_existing += 1;
        }
        let current = self.pin_key_of(item.id);
        let wanted = key.filter(|k| !taken.contains(k) && current != Some(*k));
        if let Some(wanted) = wanted.filter(|_| !item.pinned || current.is_none()) {
            self.set_pin_key(item.id, Some(wanted))?;
        }
        if let Some(old) = current {
            taken.remove(&old);
        }
        taken.extend(self.pin_key_of(item.id));
        Ok(())
    }

    /// The letter of item `id`, if it is pinned and has one.
    fn pin_key_of(&self, id: ItemId) -> Option<char> {
        self.summaries
            .get(&id)
            .filter(|summary| summary.pinned)
            .and_then(|summary| summary.pin_key)
    }
}

/// The first letter not in `taken`.
fn first_free_key(taken: &BTreeSet<char>) -> Option<char> {
    ('a'..='z').find(|key| !taken.contains(key))
}

/// Whether imported `reps` stay within what a copy can hold: text, rich text and links within
/// the text limit of the settings (an import is not cut), images no larger than a screenshot
/// (pinned screenshots come back too) that start with their format's signature, and at most
/// [`MAX_FILES`] file references.
fn within_limits(reps: &[Representation], policy: &FilterPolicy) -> bool {
    let text_fits = |len: usize| len <= policy.max_text_bytes;
    reps.iter().all(|rep| match rep {
        Representation::PlainText(text) => text_fits(text.len()),
        Representation::RichText { rtf, html, plain } => {
            text_fits(plain.len())
                && html.as_ref().is_none_or(|h| text_fits(h.len()))
                && rtf.as_ref().is_none_or(|r| text_fits(r.len()))
        }
        Representation::Url { url, title } => {
            text_fits(url.len()) && title.as_ref().is_none_or(|t| text_fits(t.len()))
        }
        Representation::Image { format, bytes, .. } => {
            !bytes.is_empty()
                && bytes.len() <= MAX_SCREENSHOT_BYTES
                && has_signature(*format, bytes.expose())
        }
        Representation::FileRef { names } => !names.is_empty() && names.len() <= MAX_FILES,
    })
}

/// One checked entry of a pins file.
struct ImportEntry {
    /// Its letter key, `a`–`z`.
    key: Option<char>,
    /// Why the file says it is sensitive.
    sensitive: Option<SensitiveReason>,
    /// Its content, decoded.
    reps: Vec<Representation>,
}

/// The entries of the pins file at `path`, checked: each with a valid key (`a`–`z`) and its
/// content decoded; `None` for an entry with content too large to keep, left undecoded. The
/// file is parsed as it is read, so it is held in memory once, as parsed values.
fn read_pins_file(path: &Path) -> Result<Vec<Option<ImportEntry>>, EngineError> {
    let file_error = |e: std::io::Error| EngineError::File(e.kind());
    let opened = std::fs::File::open(path).map_err(file_error)?;
    let size = opened.metadata().map_err(file_error)?.len();
    if size > MAX_PINS_FILE_BYTES {
        return Err(EngineError::InvalidPinsFile);
    }
    // The limit holds even when the file grows while it is read.
    let reader = std::io::BufReader::new(opened.take(MAX_PINS_FILE_BYTES));
    let file: PinsFile =
        serde_json::from_reader(reader).map_err(|_| EngineError::InvalidPinsFile)?;
    if file.format != PINS_FORMAT
        || file.version > PINS_VERSION
        || file.items.len() > MAX_PINS_ENTRIES
    {
        return Err(EngineError::InvalidPinsFile);
    }
    file.items.into_iter().map(check_entry).collect()
}

/// Checks and decodes one entry; `None` when its content is too large to keep.
fn check_entry(entry: PinnedEntry) -> Result<Option<ImportEntry>, EngineError> {
    if entry.key.is_some_and(|k| !k.is_ascii_lowercase()) {
        return Err(EngineError::InvalidPinsFile);
    }
    if entry.content.iter().any(Content::is_oversized) {
        return Ok(None);
    }
    let reps = entry
        .content
        .into_iter()
        .map(Content::into_rep)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Some(ImportEntry {
        key: entry.key,
        sensitive: entry.sensitive,
        reps,
    }))
}

/// Writes `bytes` to `path` through a temporary file in the same folder, readable by this user
/// only, so a failed write never leaves half a file.
fn write_private(path: &Path, bytes: &[u8]) -> Result<(), EngineError> {
    let file_error = |e: std::io::Error| EngineError::File(e.kind());
    let name = path
        .file_name()
        .ok_or(EngineError::File(std::io::ErrorKind::InvalidInput))?;
    let temporary = path.with_file_name(format!(".{}.partial", name.to_string_lossy()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let result = options
        .open(&temporary)
        .and_then(|mut file| file.write_all(bytes).and_then(|()| file.sync_all()))
        .and_then(|()| std::fs::rename(&temporary, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result.map_err(file_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_of_content_survives_the_file_form() {
        let reps = vec![
            Representation::PlainText(SecretString::from("demo")),
            Representation::RichText {
                rtf: Some(SecretBytes::from(&b"{\\rtf1 demo}"[..])),
                html: Some(SecretString::from("<b>demo</b>")),
                plain: SecretString::from("demo"),
            },
            Representation::Url {
                url: SecretString::from("https://example.com/"),
                title: None,
            },
            Representation::Image {
                format: ImageFormat::Gif,
                width: 2,
                height: 3,
                bytes: SecretBytes::from(&[0u8, 1, 2, 255][..]),
            },
            Representation::FileRef {
                names: vec!["file:///tmp/demo.txt".into()],
            },
        ];
        let json = serde_json::to_string(&reps.iter().map(Content::of).collect::<Vec<_>>())
            .unwrap_or_default();
        let back: Vec<Content> = serde_json::from_str(&json).unwrap_or_default();
        let back: Vec<Representation> =
            back.into_iter().filter_map(|c| c.into_rep().ok()).collect();
        assert_eq!(back, reps);
    }

    #[test]
    fn content_too_large_to_keep_is_skipped_without_being_decoded() {
        let image = |data: String| Content::Image {
            format: ImageName::Png,
            width: 1,
            height: 1,
            data,
        };
        let entry = |content| PinnedEntry {
            key: None,
            sensitive: None,
            content: vec![content],
        };
        // Not valid base64 either: decoding it would refuse the whole file.
        let huge = "%".repeat(MAX_ENCODED_CHARS + 1);

        assert!(matches!(check_entry(entry(image(huge))), Ok(None)));
        assert!(check_entry(entry(image("%%%".into()))).is_err());
        assert!(matches!(
            check_entry(entry(image("AAAA".into()))),
            Ok(Some(_))
        ));
    }
}
