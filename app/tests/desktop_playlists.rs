//! The desktop's playlists: files in `<XDG Music>/Playlists`, their chosen pictures in `<XDG Pictures>/Tını/Listeler`
//! (linked by `#EXTIMG`), entries relative to the list where the track shares its home, else absolute; trashed into
//! the freedesktop trash. The desktop's own bridge, in a home of the test's own (temporary): never the user's
//! folders. Its own process: the tests run one after the other on one UI thread (KompozR's).
#![cfg(not(target_os = "android"))]

use kompoz::graphics::{decode_to_image_bitmap, encode_png};
use kompoz::test::on_the_ui_thread;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use tini::platform::desktop::files::{image_picker_open, set_image_picker};
use tini::platform::{Written, bridge, install_bridge};
use tini::playlists::{self, Cover};
use tini_library::{Library, Track};

/// The test's root folder, removed when the process ends (its tests done, passed or not).
static ROOT: OnceLock<PathBuf> = OnceLock::new();

extern "C" fn remove_root() {
    if let Some(root) = ROOT.get() {
        let _ = std::fs::remove_dir_all(root);
    }
}

/// `root` made the test's root folder, removed when the process ends.
fn remove_at_exit(root: &Path) {
    if ROOT.set(root.to_path_buf()).is_ok() {
        // SAFETY: a plain function of no arguments registered once; it only removes the test's own folder.
        unsafe { libc::atexit(remove_root) };
    }
}

/// The test's home (made once, the environment pointed at it, the desktop's bridge installed).
fn home() -> &'static Path {
    static HOME: OnceLock<PathBuf> = OnceLock::new();
    HOME.get_or_init(|| {
        let root = std::env::temp_dir().join(format!("tini-desktop-playlists-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        remove_at_exit(&root);
        let home = root.join("home");
        std::fs::create_dir_all(home.join(".config")).unwrap();
        let home = home.canonicalize().unwrap();
        // SAFETY: set once, before anything of this process reads the environment, on the one UI thread.
        unsafe {
            std::env::set_var("HOME", &home);
            std::env::set_var("XDG_CONFIG_HOME", home.join(".config"));
            std::env::set_var("XDG_DATA_HOME", home.join(".local/share"));
            std::env::set_var("XDG_CACHE_HOME", home.join(".cache"));
        }
        install_bridge(tini::platform::desktop::bridge());
        home
    })
}

/// A library path (an absolute path without its leading `/`).
fn lib_path(p: &Path) -> String {
    p.to_str().unwrap().trim_start_matches('/').to_string()
}

fn track(id: i64, path: String, title: &str, artist: Option<&str>) -> Track {
    Track {
        id,
        album_id: id,
        uri: format!("file:///{path}"),
        name: path.rsplit('/').next().unwrap().into(),
        path,
        title: title.into(),
        artist: artist.map(String::from),
        duration_ms: 61_500,
        ..Track::default()
    }
}

/// A fresh home's lists, pictures and trash; the library of three tracks (two in the home, one on another disk).
fn setup() -> &'static Path {
    let home = home();
    for d in ["Music", "Pictures", ".local/share/Trash"] {
        let _ = std::fs::remove_dir_all(home.join(d));
    }
    tini::library::install_library(Library::new(vec![
        track(1, lib_path(&home.join("Music/A/1.flac")), "One", Some("Sia")),
        track(2, lib_path(&home.join("Music/B/2.mp3")), "Two", None),
        track(3, "mnt/disk/a.flac".into(), "Far", None),
    ]));
    playlists::set(playlists::load(&tini::library::library()));
    home
}

fn lists(home: &Path) -> PathBuf {
    home.join("Music/Playlists")
}

fn text(file: &Path) -> String {
    std::fs::read_to_string(file).unwrap()
}

fn by_name(name: &str) -> playlists::Playlist {
    playlists::all().iter().find(|p| p.name == name).cloned().unwrap()
}

fn wait(what: &str, f: impl Fn() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(start.elapsed() < Duration::from_secs(10), "waited too long for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn the_desktop_keeps_lists_in_music_and_pictures_in_pictures() {
    on_the_ui_thread(|| {
        let home = setup();
        let b = bridge();
        assert_eq!(b.playlist_dir(), lib_path(&home.join("Music/Playlists")));
        assert_eq!(b.cover_dir(), lib_path(&home.join("Pictures/Tını/Listeler")));
        assert_eq!(b.storage_roots(), vec!["/".to_string()]);
        // (nothing made before the first list is saved)
        assert!(!lists(home).exists());
    });
}

#[test]
fn create_add_rename_trash() {
    on_the_ui_thread(|| {
        let home = setup();
        let id = playlists::create("Yol", &[1]).unwrap();
        let file = lists(home).join("Yol.m3u8");
        assert_eq!(text(&file), "#EXTM3U\n#EXTINF:61,Sia - One\n../A/1.flac\n");
        playlists::add(&id, &[3, 2]).unwrap();
        assert_eq!(
            text(&file),
            "#EXTM3U\n#EXTINF:61,Sia - One\n../A/1.flac\n#EXTINF:61,Far\n/mnt/disk/a.flac\n#EXTINF:61,Two\n../B/2.mp3\n"
        );
        let tracks: Vec<Option<i64>> = by_name("Yol").entries.iter().map(|e| e.track).collect();
        assert_eq!(tracks, vec![Some(1), Some(3), Some(2)]);
        assert!(by_name("Yol").own && by_name("Yol").editable);

        // Renamed: the file takes the name, keeping its lines.
        playlists::rename(&id, "Gece Yolu").unwrap();
        let renamed = lists(home).join("Gece Yolu.m3u8");
        assert!(!file.exists());
        assert!(text(&renamed).contains("/mnt/disk/a.flac\n"));
        // (a name another list has is refused)
        playlists::create("Öbür", &[]).unwrap();
        let gece = by_name("Gece Yolu").id;
        assert_eq!(playlists::rename(&gece, "öbür"), Err(playlists::Refusal::Exists));

        // Trashed: into the freedesktop trash, with its info.
        playlists::delete(&gece).unwrap();
        assert!(!renamed.exists());
        let trash = home.join(".local/share/Trash");
        assert!(text(&trash.join("files/Gece Yolu.m3u8")).contains("/mnt/disk/a.flac\n"));
        let info = text(&trash.join("info/Gece Yolu.m3u8.trashinfo"));
        let path = format!("{}/Gece%20Yolu.m3u8", percent(lists(home).to_str().unwrap()));
        assert!(info.starts_with("[Trash Info]\n"), "{info}");
        assert!(info.contains(&format!("\nPath={path}\n")), "{info}");
        let date = info.lines().find_map(|l| l.strip_prefix("DeletionDate=")).unwrap();
        assert_eq!(date.len(), "2026-12-27T12:00:00".len(), "{date}");
        assert_eq!(&date[4..5], "-");
        assert_eq!(&date[10..11], "T");
        assert_eq!(playlists::all().len(), 1);

        // A second one of the same name: kept beside the first, both told apart.
        let again = playlists::create("Gece Yolu", &[2]).unwrap();
        playlists::delete(&again).unwrap();
        let mut trashed: Vec<String> = std::fs::read_dir(trash.join("files"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        trashed.sort();
        assert_eq!(trashed.len(), 2, "{trashed:?}");
        for name in &trashed {
            assert!(trash.join("info").join(format!("{name}.trashinfo")).is_file(), "{name}");
        }
        assert!(text(&trash.join("files").join(&trashed[1])).contains("../B/2.mp3"));
    });
}

/// A path as the trash's info writes it.
fn percent(p: &str) -> String {
    p.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[test]
fn unknown_entry_kept_after_a_save() {
    on_the_ui_thread(|| {
        let home = setup();
        std::fs::create_dir_all(lists(home)).unwrap();
        let file = lists(home).join("Eski.m3u");
        std::fs::write(&file, "#EXTM3U\n#EXTVLCOPT:x\n../Gone/x.mp3\n/elsewhere/y.ogg\n").unwrap();
        std::fs::write(lists(home).join("notes.txt"), "not a list").unwrap();
        playlists::reload();
        assert_eq!(playlists::all().len(), 1);
        let list = by_name("Eski");
        assert_eq!(list.entries.iter().map(|e| e.track).collect::<Vec<_>>(), vec![None, None]);
        assert_eq!(list.entries[0].label, "x.mp3");
        playlists::add(&list.id, &[1]).unwrap();
        assert_eq!(
            text(&file),
            "#EXTM3U\n#EXTVLCOPT:x\n../Gone/x.mp3\n/elsewhere/y.ogg\n#EXTINF:61,Sia - One\n../A/1.flac\n"
        );
        assert_eq!(by_name("Eski").entries.iter().map(|e| e.track).collect::<Vec<_>>(), vec![None, None, Some(1)]);
    });
}

#[test]
fn absolute_and_file_url_entries_of_other_players_resolve() {
    on_the_ui_thread(|| {
        let home = setup();
        std::fs::create_dir_all(lists(home)).unwrap();
        let one = home.join("Music/A/1.flac");
        let url = format!("file://{}", percent(one.to_str().unwrap()));
        std::fs::write(lists(home).join("x.m3u8"), format!("{}\n{url}\n/mnt/disk/a.flac\n", one.display())).unwrap();
        playlists::reload();
        assert_eq!(by_name("x").entries.iter().map(|e| e.track).collect::<Vec<_>>(), vec![Some(1), Some(1), Some(3)]);
    });
}

/// A picture of `w` x `h` written into the test's folder (half of it transparent).
fn picture(home: &Path, name: &str, w: i32, h: i32) -> PathBuf {
    let mut rgba = Vec::new();
    for i in 0..w * h {
        rgba.extend_from_slice(if i < w * h / 2 { &[0, 0, 0, 0] } else { &[0, 0, 255, 255] });
    }
    let file = home.join(name);
    std::fs::write(&file, encode_png(w, h, &rgba).unwrap()).unwrap();
    file
}

#[test]
fn chosen_cover_is_a_jpeg_in_pictures_linked_from_the_list() {
    on_the_ui_thread(|| {
        let home = setup();
        let id = playlists::create("Yol", &[1]).unwrap();
        let file = lists(home).join("Yol.m3u8");
        // (the portal's answer: a `file://` address)
        let png = picture(home, "Seçilen resim.png", 2048, 1024);
        let url = format!("file://{}", percent(png.to_str().unwrap()));
        set_image_picker(move || Some(url.clone()));
        playlists::choose_cover(&id);
        wait("the picture linked", || text(&file).contains("#EXTIMG"));
        assert_eq!(text(&file), "#EXTM3U\n#EXTIMG:../../Pictures/Tını/Listeler/Yol.jpg\n#EXTINF:61,Sia - One\n../A/1.flac\n");
        let jpeg = std::fs::read(home.join("Pictures/Tını/Listeler/Yol.jpg")).unwrap();
        assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);
        let bitmap = decode_to_image_bitmap(&jpeg).unwrap();
        assert_eq!((bitmap.width(), bitmap.height()), (1024, 512));
        // (the transparent half white)
        let px = bitmap.pixels();
        assert!(px[(100 * 1024 + 512) * 4..][..3].iter().all(|&c| c > 240));
        wait("the list's picture shown", || matches!(by_name("Yol").cover, Cover::Picture(_)));

        // Renamed: the picture follows the list's name.
        playlists::rename(&id, "Gece").unwrap();
        assert!(home.join("Pictures/Tını/Listeler/Gece.jpg").is_file());
        assert!(!home.join("Pictures/Tını/Listeler/Yol.jpg").exists());
        let gece = lists(home).join("Gece.m3u8");
        assert!(text(&gece).contains("#EXTIMG:../../Pictures/Tını/Listeler/Gece.jpg\n"));

        // Removed: the line dropped, Tını's picture into the trash.
        let id = by_name("Gece").id;
        playlists::remove_cover(&id).unwrap();
        assert!(!text(&gece).contains("#EXTIMG"));
        assert!(!home.join("Pictures/Tını/Listeler/Gece.jpg").exists());
        assert!(home.join(".local/share/Trash/files/Gece.jpg").is_file());
        assert!(home.join(".local/share/Trash/info/Gece.jpg.trashinfo").is_file());
    });
}

#[test]
fn a_cancelled_or_unreadable_pick_changes_nothing() {
    on_the_ui_thread(|| {
        let home = setup();
        let id = playlists::create("Yol", &[1]).unwrap();
        let file = lists(home).join("Yol.m3u8");
        let before = text(&file);
        set_image_picker(|| None);
        playlists::choose_cover(&id);
        wait("the cancelled picker closed", || !image_picker_open());
        let broken = home.join("broken.png");
        std::fs::write(&broken, b"not a picture").unwrap();
        let path = broken.to_str().unwrap().to_string();
        set_image_picker(move || Some(path.clone()));
        playlists::choose_cover(&id);
        wait("the broken pick told", || !image_picker_open());
        assert_eq!(text(&file), before);
        assert!(!home.join("Pictures/Tını/Listeler").exists());
    });
}

#[test]
fn pictures_are_written_only_in_tinis_folder() {
    on_the_ui_thread(|| {
        let home = setup();
        let b = bridge();
        let outside = lib_path(&home.join("Music/x.jpg"));
        assert_eq!(b.save_image(&outside, b"jpeg"), Written::Failed);
        assert!(!home.join("Music/x.jpg").exists());
        let inside = format!("{}/a.jpg", b.cover_dir());
        assert_eq!(b.save_image(&inside, b"jpeg"), Written::Done(inside.clone()));
        assert_eq!(b.read_image(&inside).as_deref(), Some(&b"jpeg"[..]));
        assert_eq!(b.rename_image(&inside, &outside), Written::Failed);
        assert_eq!(b.trash_image(&outside), Written::Failed);
        let other = format!("{}/b.jpg", b.cover_dir());
        assert_eq!(b.save_image(&other, b"other"), Written::Done(other.clone()));
        // (a rename never overwrites)
        assert_eq!(b.rename_image(&inside, &other), Written::Failed);
        assert_eq!(b.read_image(&other).as_deref(), Some(&b"other"[..]));
    });
}

#[test]
fn edits_at_once_are_made_one_at_a_time() {
    on_the_ui_thread(|| {
        let home = setup();
        let id = playlists::create("Yol", &[]).unwrap();
        // (as a picture's link is made off the UI thread while the user edits the list)
        let threads: Vec<_> = (0..4)
            .map(|_| {
                let id = id.clone();
                std::thread::spawn(move || (0..15).all(|_| playlists::add(&id, &[1]).is_ok()))
            })
            .collect();
        assert!(threads.into_iter().all(|t| t.join().unwrap()));
        assert_eq!(text(&lists(home).join("Yol.m3u8")).matches("../A/1.flac").count(), 60);
    });
}

#[test]
fn a_second_picture_request_waits_for_the_open_one() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static RELEASED: AtomicBool = AtomicBool::new(false);
    on_the_ui_thread(|| {
        let home = setup();
        let yol = playlists::create("Yol", &[1]).unwrap();
        let gece = playlists::create("Gece", &[2]).unwrap();
        let png = picture(home, "a.png", 64, 64);
        let path = png.to_str().unwrap().to_string();
        RELEASED.store(false, Ordering::SeqCst);
        set_image_picker(move || {
            while !RELEASED.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            Some(path.clone())
        });
        playlists::choose_cover(&yol);
        assert!(image_picker_open());
        // (asked again while the dialog is open: for another list, then for the tags editor)
        playlists::choose_cover(&gece);
        tini::tags::choose_cover();
        RELEASED.store(true, Ordering::SeqCst);
        wait("the picker closed", || !image_picker_open());
        assert!(text(&lists(home).join("Yol.m3u8")).contains("#EXTIMG:../../Pictures/Tını/Listeler/Yol.jpg"));
        assert!(!text(&lists(home).join("Gece.m3u8")).contains("#EXTIMG"));
        assert!(tini::tags::picked_cover().is_none());
        assert!(!home.join("Pictures/Tını/Listeler/Gece.jpg").exists());
    });
}
