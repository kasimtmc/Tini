//! The desktop's side: the music of the user's folders ([`scan`], remembered in an [`index`], covers from [`cover`]),
//! watched for changes ([`watch`]), the permission granted, XDG's cache and data folders; the user's XDG folders
//! ([`xdg`]); the playlists and their pictures ([`files`]); the system's pickers ([`pick`]); the questions asked by
//! notification ([`notify`]).

pub mod cover;
pub mod files;
pub mod index;
#[cfg(unix)]
pub mod konrul;
pub mod notify;
pub mod pick;
pub mod scan;
pub mod watch;
pub mod xdg;

use super::{Bridge, Permission, PlaylistFile, TrackFile, Written};
use scan::{Scanner, path_of_uri};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

pub(crate) struct Desktop;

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

/// `folders` watched (the watch rebuilt when they changed, none when there are none; Tını's own data and cache folders
/// not, whatever folder holds them): a change in them asks the library for a scan on one of KompozR's workers, which
/// tells the app if what it holds changed.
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
    let own = [bridge().data_dir(), bridge().cache_dir()];
    *watched = Some((folders.to_vec(), watch::Watcher::new(folders, &own, on_change)));
}

/// Whether the desktop's library is being scanned now.
pub fn scanning() -> bool {
    scanner().is_scanning()
}

impl Bridge for Desktop {
    /// On the standard error (the texts are fixed ones and counts: no names nor paths).
    fn log(&self, text: &str) {
        eprintln!("tini: {text}");
    }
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
    fn ask(&self, id: u64, device: &str, question: &str, allow: &str, refuse: &str) {
        notify::ask(id, device, question, allow, refuse);
    }
    fn unask(&self, id: u64) {
        notify::unask(id);
    }
    fn scanning(&self) -> bool {
        scanning()
    }
    /// Through Konrul's local socket ([`konrul`]).
    #[cfg(unix)]
    fn konrul_call(&self, line: &str) -> Option<String> {
        konrul::call(line)
    }
    /// Files a download put on the disk: `<XDG Music>/Tını` added to the folders when one of them landed there and no
    /// added folder covers it, then the library read again.
    fn scan_files(&self, paths: &[String]) {
        let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        let folders = crate::settings::get().folders;
        if let Some(dir) = self.music_dir()
            && let Some(add) = download_folder_to_add(&dir, &paths, &folders)
            && crate::settings::add_folder(add)
        {
            // (the scan of the folders as they are now, the new one with them)
            let folders = crate::settings::get().folders;
            watch(&folders);
            scanner().query(&folders);
        }
        scanner().rescan(&paths);
    }
    /// Through KompozR's libcurl (loaded at run time).
    #[cfg(target_os = "linux")]
    fn http_get(&self, url: &str) -> Option<Vec<u8>> {
        use kompoz::media_engine::http::MediaHttp as _;
        let headers =
            [("User-Agent".to_string(), "Tini".to_string()), ("Accept".to_string(), "application/vnd.github+json".to_string())];
        let answer = kompoz::media::downloads::CurlHttp.get(url, &headers, None).ok()?;
        (answer.status == 200).then_some(answer.body)
    }
}

/// The download folder `dir`, if one of `paths` is in it and none of `folders` is it or holds it (their real paths
/// compared).
fn download_folder_to_add(dir: &Path, paths: &[PathBuf], folders: &[PathBuf]) -> Option<PathBuf> {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let real_dir = real(dir);
    let landed = paths.iter().any(|p| real(p).starts_with(&real_dir));
    let covered = folders.iter().any(|f| real_dir.starts_with(real(f)));
    (landed && !covered).then(|| dir.to_path_buf())
}

/// `bytes` written whole at `file` (a file there replaced, its permissions kept; one behind a link written where it
/// is, the link kept): through a temporary file of this write's own beside it (hidden: never scanned nor watched) and
/// a rename; `sync`: on the disk before it takes the file's name (a crash leaves the old file or the new, whole).
pub(crate) fn write_whole(file: &Path, bytes: &[u8], sync: bool) -> bool {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let real = std::fs::canonicalize(file).ok();
    let file = real.as_deref().unwrap_or(file);
    let (Some(dir), Some(name)) = (file.parent(), file.file_name()) else { return false };
    let n = WRITES.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".{}.{}-{n}.tini-tmp", name.to_string_lossy(), std::process::id()));
    let written = std::fs::File::create(&tmp).and_then(|mut f| {
        f.write_all(bytes)?;
        if sync { f.sync_all() } else { Ok(()) }
    });
    let written = written.is_ok()
        && std::fs::metadata(file).map_or(true, |m| std::fs::set_permissions(&tmp, m.permissions()).is_ok())
        && std::fs::rename(&tmp, file).is_ok();
    if !written {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// Whether a file or folder of that name is hidden (its name starts with `.`): neither scanned nor watched under an
/// added folder (a disk's `.Trash-1000`, `~/.cache`, Tını's own writes there).
pub(crate) fn hidden(name: &std::ffi::OsStr) -> bool {
    name.as_encoded_bytes().first() == Some(&b'.')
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
    fn a_download_folder_is_added_only_when_uncovered() {
        let root = std::env::temp_dir().join(format!("tini-download-folder-{}", std::process::id()));
        let tini = root.join("Music/Tını");
        std::fs::create_dir_all(&tini).unwrap();
        std::fs::create_dir_all(root.join("Other")).unwrap();
        let song = vec![tini.join("a.flac")];
        assert_eq!(download_folder_to_add(&tini, &song, &[]), Some(tini.clone()));
        assert_eq!(download_folder_to_add(&tini, &song, &[root.join("Other")]), Some(tini.clone()));
        assert_eq!(download_folder_to_add(&tini, &song, &[root.join("Music")]), None);
        assert_eq!(download_folder_to_add(&tini, &song, &[tini.clone()]), None);
        // (the same folder by another path: covered)
        assert_eq!(download_folder_to_add(&tini, &song, &[root.join("Other/../Music")]), None);
        // (nothing landed there: Konrul kept it in its own folder)
        assert_eq!(download_folder_to_add(&tini, &[root.join("Other/a.flac")], &[]), None);
        let _ = std::fs::remove_dir_all(&root);
    }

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
