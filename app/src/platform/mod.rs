//! What Tını needs of the platform: the music's tracks, the permission to read them, album covers, the app's
//! folders. Android's through TiniBridge (Kotlin, `android.rs`); the desktop's from the user's own folders
//! (`desktop/`).

use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};

#[cfg(target_os = "android")]
mod android;
#[cfg(not(target_os = "android"))]
pub mod desktop;
pub mod konrul_provider;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    /// Not asked yet: the app asks.
    None,
    Granted,
    /// Refused: the app explains, and offers to ask again or to open its settings.
    Denied,
}

/// What the phone shows for Konrul's fling: the playing local track, as a file Konrul can read.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Shown {
    /// The track's MediaStore `content://` uri.
    pub uri: String,
    pub mime: String,
    pub name: String,
}

/// A playlist file in `Music/Playlists`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistFile {
    /// Android's `content://` uri of the file.
    pub id: String,
    /// The file's name.
    pub name: String,
    /// Tını made it (others' files need the user's consent to change).
    pub own: bool,
}

/// How a write, rename or trash of a playlist file went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Written {
    /// Done; the file's id (a new one after a create or a rename).
    Done(String),
    /// Another app's file: the user's consent is needed ([`Bridge::ask_consent`]).
    NeedsConsent,
    Failed,
}

/// A track's file opened for its tags.
#[derive(Debug, PartialEq, Eq)]
pub enum TrackFile {
    /// A descriptor (Android's), owned by the receiver: closed once used.
    Fd(i32),
    /// A file by its path (the desktop's, the tests').
    Path(PathBuf),
}

pub trait Bridge: Send + Sync {
    /// The phone's audio, as tini-library's tracks.
    fn query_audio(&self) -> Vec<tini_library::Track>;
    fn permission(&self) -> Permission;
    /// The system asked for the permission; its answer comes as a library change.
    fn request_permission(&self);
    /// The system's settings page of the app (a permission refused for good).
    fn open_app_settings(&self);
    /// An album's cover written as a JPEG at `out`, `size` pixels at most; false if there is none.
    fn cover(&self, album_id: i64, track_uri: &str, size: u32, out: &Path) -> bool;
    fn cache_dir(&self) -> PathBuf;
    /// The app's own lasting files (the settings).
    fn data_dir(&self) -> PathBuf;
    /// Whether the platform is there yet (Android's: not before the activity's `nativeInit`): until then its
    /// answers are placeholders (no permission, a temporary folder) that must not be kept.
    fn is_ready(&self) -> bool {
        true
    }
    /// A line for the developer's log (Android's logcat, tag `tini`); never a name, a url or a token.
    fn log(&self, _text: &str) {}
    /// The audio's absolute paths by track id (Android's MediaStore `DATA`), where the library's own paths are
    /// relative to their storage volume; empty where they aren't (the desktop's are absolute already). Blocking.
    fn audio_paths(&self) -> Vec<(i64, String)> {
        Vec::new()
    }
    /// One line of Konrul's API and its answer line; `None` when Konrul can't be asked (not installed, or it
    /// threw). Blocks up to 25 s: never on the UI thread.
    fn konrul_call(&self, _line: &str) -> Option<String> {
        None
    }
    /// The phone's public `Music/Tını` folder (made if missing), where downloads go; `None` where there is none.
    fn music_dir(&self) -> Option<PathBuf> {
        None
    }
    /// Tells the system's media scanner about new files (`MediaScannerConnection.scanFile`), so they show up in
    /// the library.
    fn scan_files(&self, _paths: &[String]) {}
    /// Sends the `content://` `uris` (the phone's own tracks) to `device` (a Konrul device id) through Konrul's
    /// `SEND_TO_DEVICE`; `None`: Konrul's own fling target. The answer comes later as `ui::send::sent`.
    fn send_to_device(&self, _uris: &[String], _device: Option<&str>) {}
    /// What Konrul's fling gets of this phone now (`None`: nothing to send).
    fn set_shown(&self, _shown: Option<Shown>) {}
    /// The folder of the playlist files, as a library path (Android's `Music/Playlists`; the desktop's
    /// `<XDG Music>/Playlists`, its absolute path without the leading `/`).
    fn playlist_dir(&self) -> String {
        tini_library::PLAYLIST_DIR.to_string()
    }
    /// The folder of Tını's own list pictures, as a library path (Android's `Pictures/Tını/Listeler`; the desktop's
    /// `<XDG Pictures>/Tını/Listeler`, likewise).
    fn cover_dir(&self) -> String {
        tini_library::COVER_DIR.to_string()
    }
    /// The storage's roots: an absolute playlist entry under one of them maps to a library path (Android's two; the
    /// desktop's `/`).
    fn storage_roots(&self) -> Vec<String> {
        tini_library::ANDROID_ROOTS.iter().map(|r| r.to_string()).collect()
    }
    /// The playlist files (`.m3u`, `.m3u8`) in [`playlist_dir`](Self::playlist_dir).
    fn playlists(&self) -> Vec<PlaylistFile> {
        Vec::new()
    }
    /// The file's bytes; `None` if it can't be read.
    fn read_playlist(&self, _id: &str) -> Option<Vec<u8>> {
        None
    }
    /// Writes `text` into the file `id`, or (`id: None`) into a new file `name` in `Music/Playlists`.
    fn write_playlist(&self, _id: Option<&str>, _name: &str, _text: &str) -> Written {
        Written::Failed
    }
    fn rename_playlist(&self, _id: &str, _name: &str) -> Written {
        Written::Failed
    }
    /// Moves the file to the trash.
    fn trash_playlist(&self, _id: &str) -> Written {
        Written::Failed
    }
    /// A picture's bytes (`path`: library-relative, e.g. `Pictures/Tını/Listeler/Yol.jpg`); `None` if it can't be
    /// read.
    fn read_image(&self, _path: &str) -> Option<Vec<u8>> {
        None
    }
    /// Creates or overwrites Tını's own picture at `path`.
    fn save_image(&self, _path: &str, _jpeg: &[u8]) -> Written {
        Written::Failed
    }
    fn rename_image(&self, _from: &str, _to: &str) -> Written {
        Written::Failed
    }
    fn trash_image(&self, _path: &str) -> Written {
        Written::Failed
    }
    /// Shows the system's photo picker; the answer comes as `crate::picker::picked` (JPEG bytes scaled by the
    /// platform; a cancel and a picture it couldn't read told apart: `crate::picker::Picked`).
    fn pick_image(&self) {}
    /// Shows the system's dialog for the user's consent to change (or `trash`) another app's file; the answer
    /// comes as `crate::playlists::consented`.
    fn ask_consent(&self, _id: &str, _trash: bool) {}
    /// The track's file (`uri`: its `content://` uri) opened to read its tags, or (`write`) to read and write them;
    /// `None` if it can't be opened.
    fn open_track(&self, _uri: &str, _write: bool) -> Option<TrackFile> {
        None
    }
    /// Asks the user's consent, once for all of them, to change the files of these tracks (none is needed for
    /// Tını's own); the answer comes as `crate::tags::consented`.
    fn ask_tags_consent(&self, _uris: &[String]) {
        crate::tags::consented(true)
    }
    /// Tells the system's media scanner the tracks' files changed (the library then reads them again).
    fn rescan(&self, _uris: &[String]) {}
    /// Whether the library is being read now (the desktop's scan of its folders): an empty library may only be not
    /// read yet.
    fn scanning(&self) -> bool {
        false
    }
    /// Asks the user `question` by a notification with two buttons, `allow` and `refuse` (Tını not in front: another
    /// device, `device`, wants to control it); the answer comes as `crate::remote::trust::answered(id, device,
    /// allow)`, the notification carrying both. From any thread.
    fn ask(&self, _id: u64, _device: &str, _question: &str, _allow: &str, _refuse: &str) {}
    /// Takes away the notification of question `id` (answered otherwise: in the app's dialog).
    fn unask(&self, _id: u64) {}
    /// Tını plays for another device's Tını now (`on`: its first controller came), or no longer (the last one left):
    /// Android keeps the process by a foreground service meanwhile. From any thread.
    fn serve(&self, _on: bool) {}
    /// An HTTPS GET's body when it answered 200 (for the update check); none otherwise, or where there is no client.
    fn http_get(&self, _url: &str) -> Option<Vec<u8>> {
        None
    }
}

/// A test's bridge in place of the platform's ([`install_bridge`]).
static INSTALLED: RwLock<Option<&'static dyn Bridge>> = RwLock::new(None);

pub fn bridge() -> &'static dyn Bridge {
    if let Some(b) = *INSTALLED.read().unwrap_or_else(|e| e.into_inner()) {
        return b;
    }
    #[cfg(target_os = "android")]
    return android::bridge();
    #[cfg(not(target_os = "android"))]
    return desktop::bridge();
}

/// Makes `b` the app's bridge (a UI test's fake platform).
#[doc(hidden)]
pub fn install_bridge(b: &'static dyn Bridge) {
    *INSTALLED.write().unwrap_or_else(|e| e.into_inner()) = Some(b);
}

type OnChange = Box<dyn Fn() + Send + Sync>;

/// Told when the library (or the permission) changed.
static ON_CHANGE: Mutex<Option<OnChange>> = Mutex::new(None);

/// What is told when the library or the permission changed: registered once by the UI (a later one replaces it).
pub fn on_library_changed(f: impl Fn() + Send + Sync + 'static) {
    *ON_CHANGE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(f));
}

/// The library or the permission changed: what the UI registered is told.
pub fn library_changed() {
    if let Some(f) = ON_CHANGE.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        f()
    }
}
