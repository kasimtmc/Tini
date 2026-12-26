//! Tını's platform-free library logic: tracks, formats, grouping, search and sorting.

mod format;
mod rows;
mod track;

pub use format::{Format, format_of};
pub use rows::{ROW_FIELDS, tracks_from_rows};
pub use track::Track;
