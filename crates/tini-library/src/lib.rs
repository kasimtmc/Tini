//! Tını's platform-free library logic: tracks, formats, grouping, search and sorting.

mod format;
mod library;
mod rows;
mod text;
mod track;

pub use format::{Format, format_of};
pub use rows::{ROW_FIELDS, tracks_from_rows};
pub use track::Track;
pub use library::{Album, Artist, Folder, Library, SearchResult};
pub use text::{fold, sort_key};
