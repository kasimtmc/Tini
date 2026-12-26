//! The desktop's side: no music yet (the folders' scanner comes next), the permission granted, XDG's cache and data
//! folders; the user's XDG folders ([`xdg`]).

pub mod xdg;

use super::{Bridge, Permission};
use std::path::{Path, PathBuf};

struct Desktop;

impl Bridge for Desktop {
    fn query_audio(&self) -> Vec<tini_library::Track> {
        Vec::new()
    }
    fn permission(&self) -> Permission {
        Permission::Granted
    }
    fn request_permission(&self) {}
    fn open_app_settings(&self) {}
    fn cover(&self, _: i64, _: &str, _: u32, _: &Path) -> bool {
        false
    }
    fn cache_dir(&self) -> PathBuf {
        xdg_base("XDG_CACHE_HOME", ".cache").join("tini")
    }
    fn data_dir(&self) -> PathBuf {
        xdg_base("XDG_DATA_HOME", ".local/share").join("tini")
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
    fn the_desktop_has_no_music_and_its_own_folders() {
        let b = bridge();
        assert!(b.query_audio().is_empty());
        assert_eq!(b.permission(), Permission::Granted);
        assert!(b.cache_dir().ends_with("tini"));
        assert!(b.data_dir().ends_with("tini"));
        assert_ne!(b.cache_dir(), b.data_dir());
    }
}
