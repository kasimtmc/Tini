//! The desktop's side: the music of the user's folders ([`scan`], remembered in an [`index`], covers from [`cover`]),
//! watched for changes ([`watch`]), the permission granted, XDG's cache and data folders; the user's XDG folders
//! ([`xdg`]); the playlists and their pictures ([`files`]).

pub mod cover;
pub mod files;
pub mod index;
pub mod scan;
pub mod watch;
pub mod xdg;

use super::{Bridge, Permission, PlaylistFile, TrackFile, Written};
use scan::{Scanner, path_of_uri};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

struct Desktop;

/// The app's library: the index in `data_dir()/library-index`, the files read through KompozR's audio tags, a change
/// told to the app's library.
fn scanner() -> &'static Arc<Scanner> {
    static SCANNER: OnceLock<Arc<Scanner>> = OnceLock::new();
    SCANNER.get_or_init(|| {
        Scanner::new(
            bridge().data_dir().join("library-index"),
            Box::new(scan::read_tags),
            Box::new(super::library_changed),
        )
    })
}

/// `folders` watched (the watch rebuilt when they changed, none when there are none): a change in them asks the
/// library for a scan on one of KompozR's workers, which tells the app if what it holds changed.
fn watch(folders: &[PathBuf]) {
    static WATCHED: Mutex<Option<(Vec<PathBuf>, watch::Watcher)>> = Mutex::new(None);
    let mut watched = WATCHED.lock().unwrap_or_else(|e| e.into_inner());
    if watched.as_ref().map_or(folders.is_empty(), |(f, _)| f == folders) {
        return;
    }
    // (the old watch stopped before the new one starts)
    *watched = None;
    if folders.is_empty() {
        return;
    }
    let on_change = Box::new(|| kompoz::coroutines::run_in_background(|| scanner().rescan(&[])));
    *watched = Some((folders.to_vec(), watch::Watcher::new(folders, on_change)));
}

/// Whether the desktop's library is being scanned now.
pub fn scanning() -> bool {
    scanner().is_scanning()
}

impl Bridge for Desktop {
    fn query_audio(&self) -> Vec<tini_library::Track> {
        let folders = crate::settings::get().folders;
        watch(&folders);
        scanner().query(&folders)
    }
    fn permission(&self) -> Permission {
        Permission::Granted
    }
    fn request_permission(&self) {}
    fn open_app_settings(&self) {}
    fn cover(&self, _: i64, track_uri: &str, size: u32, out: &Path) -> bool {
        path_of_uri(track_uri).is_some_and(|p| cover::write_cover(&p, out, size))
    }
    fn cache_dir(&self) -> PathBuf {
        xdg_base("XDG_CACHE_HOME", ".cache").join("tini")
    }
    fn data_dir(&self) -> PathBuf {
        xdg_base("XDG_DATA_HOME", ".local/share").join("tini")
    }
    /// `<XDG Music>/Tını`, made if missing.
    fn music_dir(&self) -> Option<PathBuf> {
        let dir = xdg::music_dir_root().join("Tını");
        std::fs::create_dir_all(&dir).ok()?;
        Some(dir)
    }
    /// `<XDG Music>/Playlists`.
    fn playlist_dir(&self) -> String {
        files::library_path(&files::playlist_folder())
    }
    /// `<XDG Pictures>/Tını/Listeler`.
    fn cover_dir(&self) -> String {
        files::library_path(&files::cover_folder())
    }
    /// The whole disk: the library's paths are absolute ones.
    fn storage_roots(&self) -> Vec<String> {
        vec!["/".to_string()]
    }
    fn playlists(&self) -> Vec<PlaylistFile> {
        files::playlists()
    }
    fn read_playlist(&self, id: &str) -> Option<Vec<u8>> {
        files::read_playlist(id)
    }
    fn write_playlist(&self, id: Option<&str>, name: &str, text: &str) -> Written {
        files::write_playlist(id, name, text)
    }
    fn rename_playlist(&self, id: &str, name: &str) -> Written {
        files::rename_playlist(id, name)
    }
    fn trash_playlist(&self, id: &str) -> Written {
        files::trash_playlist(id)
    }
    fn read_image(&self, path: &str) -> Option<Vec<u8>> {
        files::read_image(path)
    }
    fn save_image(&self, path: &str, jpeg: &[u8]) -> Written {
        files::save_image(path, jpeg)
    }
    fn rename_image(&self, from: &str, to: &str) -> Written {
        files::rename_image(from, to)
    }
    fn trash_image(&self, path: &str) -> Written {
        files::trash_image(path)
    }
    fn pick_image(&self) {
        files::pick_image()
    }
    fn open_track(&self, uri: &str, _write: bool) -> Option<TrackFile> {
        path_of_uri(uri).filter(|p| p.is_file()).map(TrackFile::Path)
    }
    fn rescan(&self, uris: &[String]) {
        let paths: Vec<PathBuf> = uris.iter().filter_map(|u| path_of_uri(u)).collect();
        scanner().rescan(&paths);
    }
    fn scanning(&self) -> bool {
        scanning()
    }
}

pub fn bridge() -> &'static dyn Bridge {
    static DESKTOP: Desktop = Desktop;
    &DESKTOP
}

pub(crate) fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

/// `$XDG_<name>` if set (and absolute, as the spec wants), else `~/<fallback>`.
pub(crate) fn xdg_base(name: &str, fallback: &str) -> PathBuf {
    std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home().join(fallback))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_has_its_own_folders() {
        // (its music is the user's folders': `tests/desktop_scan.rs`, never the user's own)
        let b = bridge();
        assert_eq!(b.permission(), Permission::Granted);
        assert!(b.cache_dir().ends_with("tini"));
        assert!(b.data_dir().ends_with("tini"));
        assert_ne!(b.cache_dir(), b.data_dir());
    }
}
