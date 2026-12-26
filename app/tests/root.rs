//! Tını's first screen: the app composed headless shows its name. A fake bridge plays the platform (no permission
//! yet, its own temporary folders): the machine's real files are never read. Its own process: one UI thread.

use std::path::{Path, PathBuf};
use tini::platform::{Bridge, Permission, install_bridge};
use tini_library::Track;

struct NotAsked {
    dir: PathBuf,
}

impl Bridge for NotAsked {
    fn query_audio(&self) -> Vec<Track> {
        Vec::new()
    }
    fn permission(&self) -> Permission {
        Permission::None
    }
    fn request_permission(&self) {}
    fn open_app_settings(&self) {}
    fn cover(&self, _: i64, _: &str, _: u32, _: &Path) -> bool {
        false
    }
    fn cache_dir(&self) -> PathBuf {
        self.dir.join("cache")
    }
    fn data_dir(&self) -> PathBuf {
        self.dir.join("data")
    }
}

#[test]
fn the_app_shows_its_name() {
    let dir = std::env::temp_dir().join(format!("tini-root-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    install_bridge(Box::leak(Box::new(NotAsked { dir })));
    let rule = kompoz::test::KompozTestRule::new(tini::App);
    rule.wait_for_idle();
    rule.on_node_with_text("Tını").assert_exists();
}
