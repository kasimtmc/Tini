//! What Tını needs of the platform: the music's tracks, the permission to read them, album covers, the app's
//! folders. Android's through TiniBridge (Kotlin, `android.rs`); the desktop's an empty library (`desktop.rs`, a
//! development host only in this version).

use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[cfg(target_os = "android")]
mod android;
#[cfg(not(target_os = "android"))]
mod desktop;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    /// Not asked yet: the app asks.
    None,
    Granted,
    /// Refused: the app explains, and offers to ask again or to open its settings.
    Denied,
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
}

pub fn bridge() -> &'static dyn Bridge {
    #[cfg(target_os = "android")]
    return android::bridge();
    #[cfg(not(target_os = "android"))]
    return desktop::bridge();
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
