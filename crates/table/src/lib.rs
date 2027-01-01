//! Tables (`.CT`), loaded and saved without losing anything.
//!
//! [`xml`] keeps the file's exact text, so whatever we do not understand or did
//! not touch is written back byte for byte. [`table`] is the typed view on top.
//! Nothing of our own is added to a file.

pub mod hotkeys;
pub mod table;
pub mod xml;

pub use hotkeys::Hotkey;
pub use table::*;
pub use xml::{Document, NodeId};
