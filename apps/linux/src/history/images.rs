//! The selected image, for pinning it to the screen or annotating it (as on Windows).

use cy_ffi::{ImageFormat, ItemKind, PasteRepresentation, SavedAnnotation};

use super::History;

impl History {
    /// The selected image as PNG; `None` for other kinds.
    pub(super) fn selected_png(&self) -> Option<Vec<u8>> {
        let item = self.items.get(self.selected)?;
        if item.kind != ItemKind::Image {
            return None;
        }
        let representations = self.engine.payload(item.id.clone()).ok()?;
        representations
            .into_iter()
            .find_map(|representation| match representation {
                PasteRepresentation::Image {
                    format: ImageFormat::Png,
                    bytes,
                    ..
                } => Some(bytes),
                _ => None,
            })
    }

    /// The editor's source of the selected image, when it was made in the editor.
    pub(super) fn selected_annotation(&self) -> Option<SavedAnnotation> {
        let item = self.items.get(self.selected)?;
        if item.kind != ItemKind::Image {
            return None;
        }
        self.engine.annotation(item.id.clone()).ok().flatten()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use cy_ffi::{AnnotationDocument, CapturedImage, ImageOrigin, SupercyEngine};

    use crate::capture::{Content, snapshot};
    use crate::history::{Action, History};
    use crate::image::{Rgba, encode_png};
    use crate::input::Command;
    use crate::keystore::MemoryKeystore;

    const NOW: u64 = 1_700_000_000_000;

    fn engine() -> (tempfile::TempDir, Arc<SupercyEngine>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_string_lossy().into_owned();
        let engine = SupercyEngine::open(path, Arc::new(MemoryKeystore::default()), NOW).unwrap();
        (dir, engine)
    }

    fn png(value: u8) -> Vec<u8> {
        encode_png(&Rgba {
            width: 4,
            height: 4,
            pixels: vec![value; 64],
        })
        .unwrap()
    }

    fn copy(engine: &SupercyEngine, target: &str, data: Vec<u8>, at: u64) {
        let targets = vec![(target.to_owned(), Content::Data(data))];
        engine.ingest(snapshot(targets, None, at)).unwrap();
    }

    #[test]
    fn images_can_be_pinned_and_annotated_and_text_cannot() {
        let (_dir, engine) = engine();
        let image = png(50);
        copy(&engine, "image/png", image.clone(), NOW);
        copy(&engine, "UTF8_STRING", b"text".to_vec(), NOW + 1);
        let mut history = History::new(engine, "Snippets");
        for command in [Command::PinToScreen, Command::Edit, Command::CopyText] {
            assert_eq!(history.apply(command, NOW), Action::Nothing, "{command:?}");
        }
        history.select(1);
        assert_eq!(
            history.apply(Command::PinToScreen, NOW),
            Action::PinImage(image.clone())
        );
        assert_eq!(history.apply(Command::Edit, NOW), Action::EditImage(image));
        assert_eq!(
            history.apply(Command::CopyText, NOW),
            Action::NoTextRecognition
        );
    }

    #[test]
    fn an_edited_image_opens_with_its_shapes() {
        let (_dir, engine) = engine();
        let base = png(90);
        let document = AnnotationDocument::from_png(base.clone(), 1.0).unwrap();
        let source = cy_ffi::SavedAnnotation {
            base_png: base,
            scale: 1.0,
            document: document.save().unwrap(),
        };
        engine
            .ingest_image(
                CapturedImage {
                    format: cy_ffi::ImageFormat::Png,
                    bytes: png(20),
                    width: 4,
                    height: 4,
                    thumbnail: None,
                    origin: ImageOrigin::Edited,
                    annotation: Some(source.clone()),
                },
                NOW,
            )
            .unwrap();
        let mut history = History::new(engine, "Snippets");
        assert_eq!(history.apply(Command::Edit, NOW), Action::EditSaved(source));
    }
}
