//! Without the permission, or without music, the app explains instead of showing an empty screen (on the desktop:
//! a button to add a folder, or that the added ones have no songs). A fake bridge
//! plays the platform. Its own process: the tests run one after the other on one UI thread (KompozR's).

use kompoz::named_args;
use kompoz::resources::{
    DensityQualifier, LanguageQualifier, RegionQualifier, ResourceEnvironment, StringResource, ThemeQualifier,
    get_string_in, run_blocking,
};
use kompoz::test::{KompozTestRule, on_the_ui_thread};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use tini::Res;
use tini::platform::{Bridge, Permission, install_bridge};
use tini_library::Track;

struct Fake {
    permission: Mutex<Permission>,
    tracks: Mutex<Vec<Track>>,
    asked: AtomicUsize,
    settings_opened: AtomicUsize,
    covers: AtomicUsize,
    scanning: AtomicBool,
    /// Whether a read of added folders starts their scan (as the desktop's scanner does).
    scans_on_read: AtomicBool,
    dir: PathBuf,
}

impl Bridge for Fake {
    fn query_audio(&self) -> Vec<Track> {
        if self.scans_on_read.load(Ordering::SeqCst) && !tini::settings::get().folders.is_empty() {
            self.scanning.store(true, Ordering::SeqCst);
        }
        self.tracks.lock().unwrap().clone()
    }
    fn permission(&self) -> Permission {
        *self.permission.lock().unwrap()
    }
    fn request_permission(&self) {
        self.asked.fetch_add(1, Ordering::SeqCst);
    }
    fn open_app_settings(&self) {
        self.settings_opened.fetch_add(1, Ordering::SeqCst);
    }
    fn cover(&self, album_id: i64, _: &str, _: u32, out: &Path) -> bool {
        self.covers.fetch_add(1, Ordering::SeqCst);
        album_id == 7 && std::fs::write(out, b"jpeg").is_ok()
    }
    fn cache_dir(&self) -> PathBuf {
        self.dir.join("cache")
    }
    fn data_dir(&self) -> PathBuf {
        self.dir.join("data")
    }
    fn scanning(&self) -> bool {
        self.scanning.load(Ordering::SeqCst)
    }
}

/// The fake, installed once for the process; each test sets what it plays.
fn fake(permission: Permission, tracks: usize) -> &'static Fake {
    static FAKE: OnceLock<&'static Fake> = OnceLock::new();
    let f = *FAKE.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("tini-permission-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let f: &'static Fake = Box::leak(Box::new(Fake {
            permission: Mutex::new(Permission::None),
            tracks: Mutex::new(Vec::new()),
            asked: AtomicUsize::new(0),
            settings_opened: AtomicUsize::new(0),
            covers: AtomicUsize::new(0),
            scanning: AtomicBool::new(false),
            scans_on_read: AtomicBool::new(false),
            dir,
        }));
        install_bridge(f);
        f
    });
    *f.permission.lock().unwrap() = permission;
    *f.tracks.lock().unwrap() = (1..=tracks as i64)
        .map(|id| Track {
            id,
            uri: format!("content://media/external/audio/media/{id}"),
            name: format!("{id}.flac"),
            title: format!("Song {id}"),
            album_id: 7,
            ..Track::default()
        })
        .collect();
    f
}

/// The string as the test host shows it (in English, whatever the machine's language).
fn text(r: StringResource) -> String {
    let english = ResourceEnvironment::new(
        LanguageQualifier::new("en"),
        RegionQualifier::new(""),
        ThemeQualifier::select_by_value(false),
        DensityQualifier::Mdpi,
    );
    run_blocking(get_string_in(&english, &r)).unwrap()
}

/// Waits (the clock advancing: the library is read on a worker after a short wait) until `t` shows.
fn wait_for_text(rule: &KompozTestRule, t: &str) {
    let t2 = t.to_string();
    named_args!(rule.wait_until(
        condition_description = Some(t),
        timeout_millis = 5_000,
        condition = || !rule.on_all_nodes_with_text(&t2).is_empty()
    ));
}

#[test]
fn no_permission_shows_explainer() {
    on_the_ui_thread(|| {
        let f = fake(Permission::None, 0);
        let rule = KompozTestRule::new(tini::App);
        let allow = text(Res::string::permission_allow());
        wait_for_text(&rule, &allow);
        rule.on_node_with_text(&text(Res::string::permission_explain())).assert_exists();
        rule.on_node_with_text(&allow).perform_click();
        assert_eq!(f.asked.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn denied_offers_settings() {
    on_the_ui_thread(|| {
        let f = fake(Permission::Denied, 0);
        let rule = KompozTestRule::new(tini::App);
        let settings = text(Res::string::open_settings());
        wait_for_text(&rule, &settings);
        rule.on_node_with_text(&text(Res::string::permission_explain())).assert_exists();
        rule.on_node_with_text(&settings).perform_click();
        assert_eq!(f.settings_opened.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn no_folders_shows_add_sounds() {
    on_the_ui_thread(|| {
        fake(Permission::Granted, 0);
        tini::settings::change(|s| s.folders.clear());
        let picked = std::env::temp_dir().join(format!("tini-permission-picked-{}", std::process::id()));
        let p = picked.clone();
        tini::ui::folders::set_picker(move || Some(p.display().to_string()));
        let rule = KompozTestRule::new(tini::App);
        let add = text(Res::string::add_sounds());
        wait_for_text(&rule, &add);
        assert_eq!(tini::library::library().tracks.len(), 0);
        // The button opens the picker; what it picked is added.
        rule.on_node_with_text(&add).perform_click();
        named_args!(rule.wait_until(
            condition_description = Some("the picked folder added"),
            timeout_millis = 5_000,
            condition = || tini::settings::get().folders == vec![picked.clone()]
        ));
        // A folder without songs: the gate says so.
        wait_for_text(&rule, &text(Res::string::folders_empty()));
        tini::settings::change(|s| s.folders.clear());
    });
}

#[test]
fn folders_without_tracks_say_so() {
    on_the_ui_thread(|| {
        fake(Permission::Granted, 0);
        tini::settings::change(|s| s.folders = vec![PathBuf::from("/nowhere/music")]);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, &text(Res::string::folders_empty()));
        rule.on_node_with_text(&text(Res::string::add_sounds())).assert_does_not_exist();
        // The folders listed there to fix: the missing one says so, its "×" takes it out, the button comes back.
        rule.on_node_with_text("/nowhere/music").assert_exists();
        rule.on_node_with_text(&text(Res::string::folder_missing())).assert_exists();
        rule.on_node_with_content_description(&text(Res::string::add_folder())).assert_exists();
        rule.on_node_with_content_description(&text(Res::string::remove_folder())).perform_click();
        wait_for_text(&rule, &text(Res::string::add_sounds()));
        assert!(tini::settings::get().folders.is_empty());
    });
}

#[test]
fn first_scan_shows_progress_not_empty() {
    on_the_ui_thread(|| {
        let f = fake(Permission::Granted, 0);
        f.scanning.store(true, Ordering::SeqCst);
        tini::settings::change(|s| s.folders = vec![PathBuf::from("/nowhere/music")]);
        let rule = KompozTestRule::new(tini::App);
        named_args!(rule.wait_until(
            condition_description = Some("the scan's ring"),
            timeout_millis = 5_000,
            condition = || !rule.on_all_nodes_with_tag("scan_progress").is_empty()
        ));
        rule.on_node_with_text(&text(Res::string::folders_empty())).assert_does_not_exist();
        // The scan done without a song (nothing told): the gate says so.
        f.scanning.store(false, Ordering::SeqCst);
        wait_for_text(&rule, &text(Res::string::folders_empty()));
        rule.on_node_with_tag("scan_progress").assert_does_not_exist();
        tini::settings::change(|s| s.folders.clear());
    });
}

#[test]
fn a_folder_added_from_the_gate_shows_the_ring_then_its_songs() {
    on_the_ui_thread(|| {
        let f = fake(Permission::Granted, 0);
        f.scans_on_read.store(true, Ordering::SeqCst);
        tini::settings::change(|s| s.folders.clear());
        let picked = std::env::temp_dir().join(format!("tini-permission-gate-{}", std::process::id()));
        let p = picked.clone();
        tini::ui::folders::set_picker(move || Some(p.display().to_string()));
        let rule = KompozTestRule::new(tini::App);
        let add = text(Res::string::add_sounds());
        wait_for_text(&rule, &add);
        rule.on_node_with_text(&add).perform_click();
        // From the tap on, the ring; never "no playable songs" while the new folder is read.
        let empty = text(Res::string::folders_empty());
        let said_empty = std::cell::Cell::new(false);
        named_args!(rule.wait_until(
            condition_description = Some("the scan's ring"),
            timeout_millis = 5_000,
            condition = || {
                said_empty.set(said_empty.get() || !rule.on_all_nodes_with_text(&empty).is_empty());
                !rule.on_all_nodes_with_tag("scan_progress").is_empty()
            }
        ));
        for _ in 0..10 {
            rule.advance_time_by(250);
            rule.wait_for_idle();
            said_empty.set(said_empty.get() || !rule.on_all_nodes_with_text(&empty).is_empty());
        }
        assert!(!said_empty.get(), "the gate said the folder was empty while it was read");
        rule.on_node_with_tag("scan_progress").assert_exists();
        // The scan done with a song: told, the library's screens show it.
        *f.tracks.lock().unwrap() = vec![Track {
            id: 1,
            uri: "content://media/external/audio/media/1".into(),
            name: "1.flac".into(),
            title: "Song 1".into(),
            ..Track::default()
        }];
        f.scans_on_read.store(false, Ordering::SeqCst);
        f.scanning.store(false, Ordering::SeqCst);
        tini::platform::library_changed();
        named_args!(rule.wait_until(
            condition_description = Some("the song read"),
            timeout_millis = 5_000,
            condition = || tini::library::library().tracks.len() == 1
        ));
        rule.wait_for_idle();
        rule.on_node_with_tag("scan_progress").assert_does_not_exist();
        rule.on_node_with_text(&empty).assert_does_not_exist();
        tini::settings::change(|s| s.folders.clear());
    });
}

#[test]
fn granted_library_is_read_and_shared() {
    on_the_ui_thread(|| {
        fake(Permission::Granted, 3);
        let rule = KompozTestRule::new(tini::App);
        named_args!(rule.wait_until(
            condition_description = Some("three tracks read"),
            timeout_millis = 5_000,
            condition = || tini::library::library().tracks.len() == 3
        ));
        rule.on_node_with_text(&text(Res::string::add_sounds())).assert_does_not_exist();
        let a = tini::library::library();
        let b = tini::library::library();
        assert!(std::sync::Arc::ptr_eq(&a, &b), "the library is shared, not copied");
    });
}

#[test]
fn covers_are_cached_on_disk_by_a_worker() {
    on_the_ui_thread(|| {
        let f = fake(Permission::Granted, 0);
        let uri = "content://media/external/audio/media/1";
        // (asked for: none yet, made on the worker)
        assert_eq!(tini::library::cover_path(7, uri, 256), None);
        let want = f.cache_dir().join("covers").join("7-256.jpg");
        let start = std::time::Instant::now();
        while tini::library::cover_path(7, uri, 256).is_none() {
            assert!(start.elapsed().as_secs() < 5, "the cover never came");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(tini::library::cover_path(7, uri, 256), Some(want));
        // An album without a cover is asked for once, not on every look.
        assert_eq!(tini::library::cover_path(8, uri, 256), None);
        std::thread::sleep(std::time::Duration::from_millis(200));
        let asked = f.covers.load(Ordering::SeqCst);
        assert_eq!(tini::library::cover_path(8, uri, 256), None);
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(f.covers.load(Ordering::SeqCst), asked);
    });
}

#[test]
fn the_explainer_rests_on_the_ground_as_the_pages_do() {
    // (the app's surface is transparent: without the ground, the window's own colour shows under the explainer, and
    // a dark theme's light text sat on a light system's white)
    on_the_ui_thread(|| {
        fake(Permission::None, 0);
        tini::ui::shell::set_image_ground(true);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, &text(Res::string::permission_allow()));
        rule.on_node_with_tag("ground_veil").assert_exists();
        tini::ui::shell::set_image_ground(false);
    });
}
