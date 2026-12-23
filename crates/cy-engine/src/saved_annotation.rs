//! The annotation source kept with an edited export, so the editor can reopen it later (FR-11.15):
//! the original base image, its scale and the editable document. The engine does not read the
//! document; it is the editor's own format and travels as opaque bytes.

use ciborium::Value;
use cy_annotate::limits::{MAX_SCALE, MIN_SCALE};
use cy_model::{ItemId, PNG_SIGNATURE};
use cy_store::MAX_ANNOTATION_BYTES;

use crate::{Engine, EngineError};

/// Version of the stored record.
const RECORD_VERSION: u64 = 1;

const KEY_VERSION: &str = "v";
const KEY_BASE_PNG: &str = "base";
const KEY_SCALE: &str = "scale";
const KEY_DOCUMENT: &str = "doc";

/// What the editor needs to reopen an edited image: the original image without the annotations,
/// its scale, and the saved annotation document.
#[derive(Clone, PartialEq, Debug)]
pub struct SavedAnnotation {
    /// The original base image (PNG), without the annotations.
    pub base_png: Vec<u8>,
    /// Pixels per point of the base image, within the editor's limits (0.5 to 4): a source the
    /// editor could not reopen is not kept.
    pub scale: f32,
    /// The saved annotation document (it excludes the base pixels).
    pub document: Vec<u8>,
}

impl SavedAnnotation {
    /// Whether it can be kept: a finite scale in range and a PNG base image.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.scale.is_finite()
            && (MIN_SCALE..=MAX_SCALE).contains(&self.scale)
            && self.base_png.starts_with(PNG_SIGNATURE)
    }

    /// The stored form: a versioned CBOR map.
    fn encode(&self) -> Option<Vec<u8>> {
        let record = Value::Map(vec![
            (KEY_VERSION.into(), RECORD_VERSION.into()),
            (KEY_BASE_PNG.into(), Value::Bytes(self.base_png.clone())),
            (KEY_SCALE.into(), Value::Float(f64::from(self.scale))),
            (KEY_DOCUMENT.into(), Value::Bytes(self.document.clone())),
        ]);
        let mut bytes = Vec::new();
        ciborium::into_writer(&record, &mut bytes).ok()?;
        Some(bytes)
    }

    /// Reads the stored form; `None` when it is damaged, from a newer version or invalid.
    fn decode(bytes: &[u8]) -> Option<Self> {
        let Value::Map(entries) = ciborium::from_reader::<Value, _>(bytes).ok()? else {
            return None;
        };
        let field = |name: &str| {
            entries
                .iter()
                .find(|(key, _)| key.as_text() == Some(name))
                .map(|(_, value)| value)
        };
        let version = field(KEY_VERSION)?.as_integer()?;
        if u64::try_from(version).ok()? != RECORD_VERSION {
            return None;
        }
        #[allow(
            clippy::cast_possible_truncation,
            reason = "the scale was stored from an f32 and is range-checked below"
        )]
        let scale = field(KEY_SCALE)?.as_float()? as f32;
        let saved = Self {
            base_png: field(KEY_BASE_PNG)?.as_bytes()?.clone(),
            scale,
            document: field(KEY_DOCUMENT)?.as_bytes()?.clone(),
        };
        saved.is_valid().then_some(saved)
    }
}

impl Engine {
    /// Keeps `saved` as the annotation source of item `id`, replacing any earlier one. An
    /// invalid or oversized source is not kept (the item itself is).
    pub(crate) fn save_annotation(
        &mut self,
        id: ItemId,
        saved: &SavedAnnotation,
    ) -> Result<(), EngineError> {
        if !saved.is_valid() {
            return Ok(());
        }
        let Some(bytes) = saved
            .encode()
            .filter(|bytes| bytes.len() <= MAX_ANNOTATION_BYTES)
        else {
            return Ok(());
        };
        self.store.save_annotation(id, &bytes)?;
        Ok(())
    }

    /// The annotation source of edited item `id`, if it has one. A damaged record reads as
    /// `None`, so the item then opens like any other image.
    ///
    /// # Errors
    ///
    /// Storage failures, including a record that cannot be decrypted.
    pub fn annotation(&self, id: ItemId) -> Result<Option<SavedAnnotation>, EngineError> {
        Ok(self
            .store
            .annotation(id)?
            .and_then(|bytes| SavedAnnotation::decode(bytes.expose())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> SavedAnnotation {
        let mut base_png = PNG_SIGNATURE.to_vec();
        base_png.extend_from_slice(b"demo pixels");
        SavedAnnotation {
            base_png,
            scale: 2.0,
            document: b"demo document".to_vec(),
        }
    }

    #[test]
    fn a_record_round_trips() {
        let saved = sample();
        let bytes = saved.encode().unwrap();
        assert_eq!(SavedAnnotation::decode(&bytes), Some(saved));
    }

    #[test]
    fn damaged_or_newer_records_read_as_none() {
        let bytes = sample().encode().unwrap();
        assert_eq!(SavedAnnotation::decode(&bytes[..bytes.len() / 2]), None);
        assert_eq!(SavedAnnotation::decode(b"not cbor at all"), None);
        let mut newer = Vec::new();
        let record = Value::Map(vec![
            (KEY_VERSION.into(), (RECORD_VERSION + 1).into()),
            (KEY_BASE_PNG.into(), Value::Bytes(sample().base_png)),
            (KEY_SCALE.into(), Value::Float(2.0)),
            (KEY_DOCUMENT.into(), Value::Bytes(Vec::new())),
        ]);
        ciborium::into_writer(&record, &mut newer).unwrap();
        assert_eq!(SavedAnnotation::decode(&newer), None);
    }

    #[test]
    fn scale_and_base_image_are_checked() {
        for scale in [0.0, 0.49, MAX_SCALE + 0.01, 8.0, f32::NAN, f32::INFINITY] {
            assert!(!SavedAnnotation { scale, ..sample() }.is_valid());
        }
        for scale in [MIN_SCALE, 1.0, MAX_SCALE] {
            assert!(SavedAnnotation { scale, ..sample() }.is_valid());
        }
        assert!(
            !SavedAnnotation {
                base_png: b"not a png".to_vec(),
                ..sample()
            }
            .is_valid()
        );
    }
}
