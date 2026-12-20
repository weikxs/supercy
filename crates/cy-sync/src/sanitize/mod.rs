//! Rich text from another device, made safe in Rust before anything renders or pastes it (M3).

mod html;
mod rtf;

pub use html::sanitize_html;
pub use rtf::sanitize_rtf;
