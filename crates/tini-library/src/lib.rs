//! Tını's platform-free library logic: tracks, formats, grouping, search and sorting.

mod format;
mod track;

pub use format::{Format, format_of};
pub use track::Track;
