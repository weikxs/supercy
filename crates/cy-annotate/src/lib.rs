//! The annotation core of Supercy's screenshot editor (design 05).
//!
//! The core owns the model and the final pixels; the shell owns the window and the live
//! preview (ADR-10):
//!
//! - [`Document`]: the base image, shapes in drawing order and a crop box. A document is a value;
//!   [`Command`]s return a new one and share everything unchanged.
//! - [`Editor`]: the current document with undo and redo, the font, hit testing and selection
//!   bounds.
//! - [`render_region`] and [`export`]: compositing with tiny-skia, pixel effects (mosaic, blur),
//!   cropping and PNG or JPEG encoding.
//! - [`STYLE_CONSTANTS`]: the drawing parameters the shell's preview uses to match the export.
//!
//! Coordinates are base-image pixels; style sizes are points, multiplied by the image's scale.
//! Every input is checked against the [`limits`], so damaged or hostile input fails with an
//! [`AnnotateError`] instead of exhausting memory or panicking.

mod codec;
mod command;
mod document;
mod editor;
mod error;
mod export;
mod geometry;
mod jpeg;
mod jpeg_tables;
pub mod limits;
mod render;
mod shape;
mod style;
mod text;

pub use command::{Applied, Arrange, Command};
pub use document::{BaseImage, Document};
pub use editor::Editor;
pub use error::AnnotateError;
/// JPEG encoding with a chosen quality, for the tests; shells encode through [`export`].
#[doc(hidden)]
pub use export::encode_jpeg;
pub use export::{ExportFormat, export};
pub use geometry::{Handle, Point, Rect};
pub use render::{Rendered, render, render_region};
pub use shape::{Shape, ShapeId, ShapeKind};
pub use style::{Rgba, STYLE_CONSTANTS, Style};
pub use text::Font;
/// Text measuring, for the tests; the editor measures through [`Editor`].
#[doc(hidden)]
pub use text::measure_text;
