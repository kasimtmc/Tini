//! The user's folders on the desktop: kept in the settings in their order, added once, removed from Tını's list
//! only (the files stay); the XDG Music folder read from `user-dirs.dirs`; the settings' "My folders" section. A
//! fake bridge plays the platform. Its own process: the tests run one after the other on one UI thread (KompozR's),
//! where the settings and the environment they change are this process's.

use kompoz::named_args;
use kompoz::resources::{
    DensityQualifier, LanguageQualifier, RegionQualifier, ResourceEnvironment, StringResource, ThemeQualifier,
    get_string_in, run_blocking,
};
use kompoz::test::{KompozTestRule, on_the_ui_thread};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use tini::Res;
use tini::platform::{Bridge, Permission, install_bridge};
use tini::settings::{self, Settings};
use tini_library::Track;

struct Fake {
    dir: PathBuf,
}

impl Bridge for Fake {
    fn query_audio(&self) -> Vec<Track> {
        // (one track: the library's screens show, the settings with them)
        vec![Track {
            id: 1,
            uri: "content://media/external/audio/media/1".into(),
            name: "1.flac".into(),
            title: "Song 1".into(),
            ..Track::default()
        }]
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
        self.dir.join("cache")
    }
    fn data_dir(&self) -> PathBuf {
        self.dir.join("data")
    }
}

/// The test's folder, the fake installed once; the folder list emptied for each test.
fn setup() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    let dir = DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("tini-folders-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        install_bridge(Box::leak(Box::new(Fake { dir: dir.clone() })));
        dir
    });
    settings::change(|s| s.folders.clear());
    dir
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

#[test]
fn folders_persist_in_order() {
    on_the_ui_thread(|| {
        let dir = setup();
        assert!(settings::add_folder(PathBuf::from("/a/b")));
        assert!(settings::add_folder(PathBuf::from("/c")));
        assert!(settings::add_folder(PathBuf::from("/x y/a=b ")));
        let want = vec![PathBuf::from("/a/b"), PathBuf::from("/c"), PathBuf::from("/x y/a=b ")];
        assert_eq!(Settings::parse(&settings::get().text()).folders, want);
        // Kept in the file, read back in the same order.
        let file = std::fs::read_to_string(dir.join("data").join("settings.txt")).unwrap();
        assert!(file.contains("folder=/a/b\nfolder=/c\n"), "{file}");
        settings::reload();
        assert_eq!(settings::get().folders, want);
    });
}

#[test]
fn adding_twice_is_refused() {
    on_the_ui_thread(|| {
        setup();
        assert!(settings::add_folder(PathBuf::from("/a")));
        assert!(!settings::add_folder(PathBuf::from("/a")));
        assert!(!settings::add_folder(PathBuf::from("/a/")));
        assert_eq!(settings::get().folders, vec![PathBuf::from("/a")]);
    });
}

#[test]
fn the_same_folder_by_another_path_is_refused() {
    on_the_ui_thread(|| {
        let dir = setup();
        let real = dir.join("real");
        std::fs::create_dir_all(&real).unwrap();
        let link = dir.join("link");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(settings::add_folder(real.clone()));
        assert!(!settings::add_folder(link.clone()));
        assert!(!settings::add_folder(dir.join("real/../real")));
        assert_eq!(settings::get().folders, vec![real]);
    });
}

#[test]
fn removing_keeps_files() {
    on_the_ui_thread(|| {
        let dir = setup();
        let music = dir.join("music");
        std::fs::create_dir_all(&music).unwrap();
        let song = music.join("song.flac");
        std::fs::write(&song, b"fLaC").unwrap();
        assert!(settings::add_folder(music.clone()));
        settings::remove_folder(&music);
        assert!(song.exists());
        assert!(settings::get().folders.is_empty());
        settings::reload();
        assert!(settings::get().folders.is_empty());
    });
}

/// Sets (or, `None`, removes) an environment variable. On the UI thread, where every test of this process runs one
/// after the other: nothing else reads the environment meanwhile.
fn set_env(name: &str, value: Option<&Path>) {
    // SAFETY: the tests of this process run one at a time on one thread (`on_the_ui_thread`).
    unsafe {
        match value {
            Some(v) => std::env::set_var(name, v),
            None => std::env::remove_var(name),
        }
    }
}

#[test]
fn user_dirs_are_read() {
    on_the_ui_thread(|| {
        use tini::platform::desktop::xdg::{music_dir_root, pictures_dir_root};
        let dir = setup().join("xdg");
        let (home, config) = (dir.join("home"), dir.join("config"));
        std::fs::create_dir_all(&config).unwrap();
        let (old_home, old_config) = (std::env::var_os("HOME"), std::env::var_os("XDG_CONFIG_HOME"));
        set_env("HOME", Some(&home));
        set_env("XDG_CONFIG_HOME", Some(&config));
        std::fs::write(
            config.join("user-dirs.dirs"),
            "# written by xdg-user-dirs-update\nXDG_MUSIC_DIR=\"$HOME/Müzik\"\nXDG_PICTURES_DIR=\"/srv/Resimler\"\n",
        )
        .unwrap();
        let read = (music_dir_root(), pictures_dir_root());
        std::fs::remove_file(config.join("user-dirs.dirs")).unwrap();
        let missing = (music_dir_root(), pictures_dir_root());
        set_env("HOME", old_home.as_deref().map(Path::new));
        set_env("XDG_CONFIG_HOME", old_config.as_deref().map(Path::new));
        assert_eq!(read, (home.join("Müzik"), PathBuf::from("/srv/Resimler")));
        assert_eq!(missing, (home.join("Music"), home.join("Pictures")));
    });
}

/// Waits (the clock advancing) until `condition` holds.
fn wait(rule: &KompozTestRule, what: &str, condition: impl Fn() -> bool) {
    named_args!(rule.wait_until(condition_description = Some(what), timeout_millis = 5_000, condition = condition));
}

#[test]
fn settings_lists_folders_with_remove() {
    on_the_ui_thread(|| {
        let dir = setup();
        let here = dir.join("Albümler");
        std::fs::create_dir_all(&here).unwrap();
        let gone = dir.join("gone");
        settings::add_folder(here.clone());
        settings::add_folder(gone.clone());
        let rule = KompozTestRule::new(tini::App);
        wait(&rule, "the library read", || tini::library::status().loaded);
        tini::ui::shell::push(tini::ui::shell::Screen::Settings);
        let (here_text, gone_text) = (here.display().to_string(), gone.display().to_string());
        wait(&rule, "the folders listed", || !rule.on_all_nodes_with_text(&gone_text).is_empty());
        rule.on_node_with_text(&text(Res::string::my_folders())).assert_exists();
        rule.on_node_with_text(&here_text).assert_exists();
        // Only the missing one says so.
        assert_eq!(rule.on_all_nodes_with_text(&text(Res::string::folder_missing())).len(), 1);
        // "×" takes the missing one out of the list.
        let remove = rule.on_all_nodes_with_content_description(&text(Res::string::remove_folder()));
        assert_eq!(remove.len(), 2);
        // (its name in a tooltip, held: the same words as its description)
        let remove_text = text(Res::string::remove_folder());
        rule.on_node_with_text(&remove_text).assert_does_not_exist();
        let at = remove.get(1).get_unclipped_bounds_in_root().center();
        rule.host().pointer_down(at, -1, 0, kompoz::ui::input::PointerType::Touch);
        rule.advance_time_by(600);
        rule.host().pointer_up(at, -1, 0);
        rule.host().pointer_exit();
        rule.advance_frame();
        rule.on_node_with_text(&remove_text).assert_exists();
        rule.advance_time_by(1600);
        rule.wait_for_idle();
        rule.on_node_with_text(&remove_text).assert_does_not_exist();
        assert_eq!(settings::get().folders.len(), 2, "a long press doesn't remove");
        let remove = rule.on_all_nodes_with_content_description(&text(Res::string::remove_folder()));
        remove.get(1).perform_click();
        rule.wait_for_idle();
        assert_eq!(settings::get().folders, vec![here.clone()]);
        rule.on_node_with_text(&gone_text).assert_does_not_exist();
        rule.on_node_with_text(&text(Res::string::folder_missing())).assert_does_not_exist();
        // "+" adds what the picker gives (the dialog itself replaced here), the portal's address read as a path.
        let picked = dir.join("Müzik dir");
        let uri = format!("file://{}/M%C3%BCzik%20dir", dir.display());
        tini::ui::folders::set_picker(move || Some(uri.clone()));
        rule.on_node_with_content_description(&text(Res::string::add_folder())).perform_click();
        wait(&rule, "the picked folder added", || settings::get().folders.len() == 2);
        assert_eq!(settings::get().folders, vec![here, picked]);
    });
}

#[test]
fn picked_addresses_are_read_as_paths() {
    use tini::ui::folders::picked_folder;
    assert_eq!(picked_folder("file:///home/u/M%C3%BCzik"), PathBuf::from("/home/u/Müzik"));
    assert_eq!(picked_folder("file:///home/u/a%20b"), PathBuf::from("/home/u/a b"));
    // (zenity's and kdialog's: plain paths, as they are)
    assert_eq!(picked_folder("/home/u/Müzik 50%"), PathBuf::from("/home/u/Müzik 50%"));
}
