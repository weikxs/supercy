//! Screenshots and edited exports entering the history (M4-06).

use cy_model as model;

use crate::engine::parse_id;
use crate::{ImageFormat, IngestResult, SupercyEngine, SupercyError};

/// Where an image made by Supercy comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ImageOrigin {
    /// A screen capture.
    Screenshot,
    /// An annotated image exported from the editor (always a new item).
    Edited,
}

/// What the editor needs to reopen an edited image (FR-11.15): pass `base_png`, `scale` and
/// `document` to `AnnotationDocument.fromSaved`.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SavedAnnotation {
    /// The original base image (PNG), without the annotations.
    pub base_png: Vec<u8>,
    /// Pixels per point of the base image, from 0.5 to 8.
    pub scale: f32,
    /// The saved annotation document (`AnnotationDocument.save()`); it excludes the base pixels.
    pub document: Vec<u8>,
}

impl From<SavedAnnotation> for cy_engine::SavedAnnotation {
    fn from(saved: SavedAnnotation) -> Self {
        Self {
            base_png: saved.base_png,
            scale: saved.scale,
            document: saved.document,
        }
    }
}

impl From<cy_engine::SavedAnnotation> for SavedAnnotation {
    fn from(saved: cy_engine::SavedAnnotation) -> Self {
        Self {
            base_png: saved.base_png,
            scale: saved.scale,
            document: saved.document,
        }
    }
}

/// An encoded image made by Supercy.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct CapturedImage {
    /// PNG or JPEG (others are refused as unsupported).
    pub format: ImageFormat,
    /// The encoded image, at most `max_screenshot_bytes()`.
    pub bytes: Vec<u8>,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// A small PNG for the history list.
    pub thumbnail: Option<Vec<u8>>,
    /// Screenshot or edited export.
    pub origin: ImageOrigin,
    /// For an edited export, its annotation source, so the editor can reopen it later. An
    /// invalid one (scale outside 0.5 to 8, base image not PNG, too large) is not kept; the
    /// image still is.
    #[uniffi(default = None)]
    pub annotation: Option<SavedAnnotation>,
}

impl From<ImageFormat> for model::ImageFormat {
    fn from(format: ImageFormat) -> Self {
        match format {
            ImageFormat::Png => Self::Png,
            ImageFormat::Tiff => Self::Tiff,
            ImageFormat::Jpeg => Self::Jpeg,
            ImageFormat::Gif => Self::Gif,
        }
    }
}

impl From<CapturedImage> for cy_engine::OwnImage {
    fn from(image: CapturedImage) -> Self {
        Self {
            format: image.format.into(),
            bytes: image.bytes,
            width: image.width,
            height: image.height,
            thumbnail: image.thumbnail,
            origin: match image.origin {
                ImageOrigin::Screenshot => cy_engine::ImageOrigin::Screenshot,
                ImageOrigin::Edited => cy_engine::ImageOrigin::Edited,
            },
            annotation: image.annotation.map(Into::into),
        }
    }
}

#[uniffi::export]
impl SupercyEngine {
    /// Stores a screenshot or an edited export as an image item. Kept while recording is paused
    /// and regardless of the clipboard rules (the user asked for it), up to 20 MB (D-10).
    ///
    /// # Errors
    ///
    /// `Internal` when storage fails.
    pub fn ingest_image(
        &self,
        image: CapturedImage,
        now_ms: u64,
    ) -> Result<IngestResult, SupercyError> {
        let mut engine = self.engine()?;
        let result = engine.ingest_image(image.into(), now_ms)?;
        self.push_changes(&mut engine);
        Ok(result.into())
    }
}

#[uniffi::export]
#[allow(
    clippy::needless_pass_by_value,
    reason = "UniFFI hands over owned values"
)]
impl SupercyEngine {
    /// The annotation source of edited item `id`, to reopen it in the editor; `nil` when the
    /// item has none (not an edited export, made before this was kept, or a damaged record).
    ///
    /// # Errors
    ///
    /// `InvalidId` or `Internal`.
    pub fn annotation(&self, id: String) -> Result<Option<SavedAnnotation>, SupercyError> {
        Ok(self
            .engine()?
            .annotation(parse_id(&id)?)?
            .map(SavedAnnotation::from))
    }
}

/// Largest screenshot or edited export the history keeps, in bytes.
#[uniffi::export]
#[must_use]
pub fn max_screenshot_bytes() -> u64 {
    cy_engine::MAX_SCREENSHOT_BYTES as u64
}

/// The source bundle id recorded on screenshot items (show a localized name for it).
#[uniffi::export]
#[must_use]
pub fn screenshot_source_id() -> String {
    cy_engine::SCREENSHOT_SOURCE_ID.to_owned()
}

/// The source bundle id recorded on edited exports.
#[uniffi::export]
#[must_use]
pub fn annotation_source_id() -> String {
    cy_engine::ANNOTATION_SOURCE_ID.to_owned()
}

#[uniffi::export]
#[allow(
    clippy::needless_pass_by_value,
    reason = "UniFFI hands over owned values"
)]
impl SupercyEngine {
    /// The pins saved for this start, when restoring pins is on and there are any (FR-13.10).
    ///
    /// # Errors
    ///
    /// `Internal`.
    pub fn saved_pins(&self) -> Result<Option<Vec<u8>>, SupercyError> {
        Ok(self.engine()?.saved_pins()?)
    }

    /// Keeps `pins` (the shell's own format, or none) for the next start; nothing is kept while
    /// restoring pins is off.
    ///
    /// # Errors
    ///
    /// `Internal`, also when they are larger than `max_saved_pins_bytes()`.
    pub fn save_pins(&self, pins: Option<Vec<u8>>) -> Result<(), SupercyError> {
        Ok(self.engine()?.save_pins(pins.as_deref())?)
    }
}

/// Largest saved pins record, in bytes.
#[uniffi::export]
#[must_use]
pub fn max_saved_pins_bytes() -> u64 {
    cy_engine::MAX_SAVED_PINS_BYTES as u64
}
