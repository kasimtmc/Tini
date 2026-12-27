//! Tını's platform-free library logic: tracks, formats, grouping, search and sorting.

mod format;
mod library;
mod playlist;
mod queue;
mod rows;
mod text;
mod track;

pub use format::{Format, format_of};
pub use library::{Album, Artist, Folder, Library, SearchResult};
pub use playlist::{
    ANDROID_ROOTS, COVER_DIR, M3u, M3uItem, PLAYLIST_DIR, decode, entry_path, extinf, file_name, list_name, relative,
    resolve,
};
pub use queue::{Queue, Repeat};
pub use rows::{ROW_FIELDS, tracks_from_rows};
pub use text::{fold, sort_key};
pub use track::Track;
