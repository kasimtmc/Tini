//! The playlists' state and edits over the bridge: a fake bridge keeps the files and records what it was asked. Its
//! own process: the tests run one after the other on one UI thread (KompozR's).

use kompoz::test::on_the_ui_thread;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use tini::platform::{Bridge, Permission, PlaylistFile, Written, install_bridge};
use tini::playlists::{self, Picked, Refusal};
use tini_library::{Library, Track};

#[derive(Default)]
struct Files {
    files: Vec<(PlaylistFile, Vec<u8>)>,
    writes: Vec<(Option<String>, String, String)>,
    renames: Vec<(String, String)>,
    trashed: Vec<String>,
    consents: Vec<(String, bool)>,
    /// Ids whose change needs consent until it is given.
    locked: Vec<String>,
    /// Ids whose bytes can't be read.
    unreadable: Vec<String>,
    /// The pictures, by library-relative path.
    pictures: Vec<(String, Vec<u8>)>,
    /// Pictures `read_image` can't read.
    unreadable_pictures: Vec<String>,
    saved_pictures: Vec<String>,
    renamed_pictures: Vec<(String, String)>,
    trashed_pictures: Vec<String>,
    picks: usize,
    /// How many times a picture's bytes were read.
    image_reads: usize,
    /// Names kept as the phone's storage keeps them: renames rename, and a name differing only in case from one
    /// there is taken (a list's rename then answers done and changes nothing, a picture's fails).
    case_insensitive: bool,
    /// Writes of a list's lines fail.
    fail_writes: bool,
    /// Picture names a rename can't take.
    fail_picture_names: Vec<String>,
}

fn files() -> &'static Mutex<Files> {
    static F: OnceLock<Mutex<Files>> = OnceLock::new();
    F.get_or_init(|| Mutex::new(Files::default()))
}

struct FakeBridge;

impl Bridge for FakeBridge {
    fn query_audio(&self) -> Vec<Track> {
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
        std::env::temp_dir()
    }
    fn data_dir(&self) -> PathBuf {
        std::env::temp_dir()
    }
    fn playlists(&self) -> Vec<PlaylistFile> {
        files().lock().unwrap().files.iter().map(|(f, _)| f.clone()).collect()
    }
    fn read_playlist(&self, id: &str) -> Option<Vec<u8>> {
        let f = files().lock().unwrap();
        if f.unreadable.iter().any(|u| u == id) {
            return None;
        }
        f.files.iter().find(|(f, _)| f.id == id).map(|(_, b)| b.clone())
    }
    fn write_playlist(&self, id: Option<&str>, name: &str, text: &str) -> Written {
        let mut f = files().lock().unwrap();
        if f.fail_writes {
            return Written::Failed;
        }
        if let Some(id) = id {
            if f.locked.iter().any(|l| l == id) {
                return Written::NeedsConsent;
            }
        }
        f.writes.push((id.map(String::from), name.into(), text.into()));
        match id {
            Some(id) => {
                let slot = f.files.iter_mut().find(|(p, _)| p.id == id).unwrap();
                slot.1 = text.as_bytes().to_vec();
                Written::Done(id.into())
            }
            None => {
                let id = format!("content://files/{name}");
                f.files.push((PlaylistFile { id: id.clone(), name: name.into(), own: true }, text.as_bytes().to_vec()));
                Written::Done(id)
            }
        }
    }
    fn rename_playlist(&self, id: &str, name: &str) -> Written {
        let mut f = files().lock().unwrap();
        f.renames.push((id.into(), name.into()));
        if f.case_insensitive {
            let taken = f.files.iter().any(|(p, _)| p.name != name && p.name.to_lowercase() == name.to_lowercase());
            if !taken {
                f.files.iter_mut().find(|(p, _)| p.id == id).unwrap().0.name = name.into();
            }
        }
        Written::Done(id.into())
    }
    fn trash_playlist(&self, id: &str) -> Written {
        if files().lock().unwrap().locked.iter().any(|l| l == id) {
            return Written::NeedsConsent;
        }
        files().lock().unwrap().trashed.push(id.into());
        Written::Done(id.into())
    }
    fn read_image(&self, path: &str) -> Option<Vec<u8>> {
        let mut f = files().lock().unwrap();
        f.image_reads += 1;
        if f.unreadable_pictures.iter().any(|u| u == path) {
            return None;
        }
        f.pictures.iter().find(|(p, _)| p == path).map(|(_, b)| b.clone())
    }
    fn save_image(&self, path: &str, jpeg: &[u8]) -> Written {
        let mut f = files().lock().unwrap();
        f.saved_pictures.push(path.into());
        f.pictures.retain(|(p, _)| p != path);
        f.pictures.push((path.into(), jpeg.to_vec()));
        Written::Done(path.into())
    }
    fn rename_image(&self, from: &str, to: &str) -> Written {
        let mut f = files().lock().unwrap();
        f.renamed_pictures.push((from.into(), to.into()));
        if f.fail_picture_names.iter().any(|n| n == to) {
            return Written::Failed;
        }
        if f.case_insensitive && f.pictures.iter().any(|(p, _)| p != to && p.to_lowercase() == to.to_lowercase()) {
            return Written::Failed;
        }
        if let Some(p) = f.pictures.iter_mut().find(|(p, _)| p == from) {
            p.0 = to.into();
        }
        Written::Done(to.into())
    }
    fn trash_image(&self, path: &str) -> Written {
        let mut f = files().lock().unwrap();
        f.trashed_pictures.push(path.into());
        f.pictures.retain(|(p, _)| p != path);
        Written::Done(path.into())
    }
    fn pick_image(&self) {
        files().lock().unwrap().picks += 1;
    }
    fn ask_consent(&self, id: &str, trash: bool) {
        files().lock().unwrap().consents.push((id.into(), trash));
    }
}

fn track(id: i64, path: &str, title: &str, artist: Option<&str>) -> Track {
    Track {
        id,
        album_id: id,
        uri: format!("content://media/external/audio/media/{id}"),
        path: path.into(),
        name: path.rsplit('/').next().unwrap().into(),
        title: title.into(),
        artist: artist.map(String::from),
        duration_ms: 61_500,
        ..Track::default()
    }
}

/// A fresh set of files and the library of two tracks.
fn setup(lists: Vec<(&str, bool, &[u8])>) {
    install_bridge(Box::leak(Box::new(FakeBridge)));
    tini::library::install_library(Library::new(vec![
        track(1, "Music/A/1.flac", "One", Some("Sia")),
        track(2, "Music/B/2.mp3", "Two", None),
    ]));
    *files().lock().unwrap() = Files {
        files: lists
            .into_iter()
            .map(|(name, own, bytes)| {
                (PlaylistFile { id: format!("content://files/{name}"), name: name.into(), own }, bytes.to_vec())
            })
            .collect(),
        ..Files::default()
    };
    // (the loader's fresh read: nothing of an earlier test's pictures is kept)
    playlists::set(playlists::load(&tini::library::library()));
}

fn id(name: &str) -> String {
    format!("content://files/{name}")
}

fn text_of(name: &str) -> String {
    let f = files().lock().unwrap();
    String::from_utf8(f.files.iter().find(|(p, _)| p.name == name).unwrap().1.clone()).unwrap()
}

fn tracks_of(name: &str) -> Vec<Option<i64>> {
    playlists::get(&id(name)).unwrap().entries.iter().map(|e| e.track).collect()
}

#[test]
fn lists_load_with_missing_lines() {
    on_the_ui_thread(|| {
        setup(vec![("Yol.m3u8", true, b"#EXTM3U\n../A/1.flac\n../Gone/x.mp3\n")]);
        let all = playlists::all();
        assert_eq!(all[0].name, "Yol");
        assert!(all[0].editable);
        assert_eq!(tracks_of("Yol.m3u8"), vec![Some(1), None]);
        assert_eq!(all[0].entries[1].label, "x.mp3");
    });
}

#[test]
fn create_writes_m3u8_with_extinf() {
    on_the_ui_thread(|| {
        setup(vec![]);
        let made = playlists::create("Yol", &[1, 2, -5]).unwrap();
        assert_eq!(made, id("Yol.m3u8"));
        assert_eq!(text_of("Yol.m3u8"), "#EXTM3U\n#EXTINF:61,Sia - One\n../A/1.flac\n#EXTINF:61,Two\n../B/2.mp3\n");
        assert_eq!(playlists::all().len(), 1);
    });
}

#[test]
fn create_refuses_blank_and_existing_names() {
    on_the_ui_thread(|| {
        setup(vec![("Yol.m3u8", true, b"#EXTM3U\n")]);
        assert_eq!(playlists::create("  ", &[1]), Err(Refusal::Blank));
        assert_eq!(playlists::create("yol", &[1]), Err(Refusal::Exists));
        assert!(files().lock().unwrap().writes.is_empty());
    });
}

#[test]
fn add_appends_and_keeps_other_lines() {
    on_the_ui_thread(|| {
        setup(vec![("L.m3u8", true, b"#EXTM3U\n#PLAYLIST:x\nweird/thing.xyz\n")]);
        playlists::add(&id("L.m3u8"), &[2]).unwrap();
        assert_eq!(
            text_of("L.m3u8"),
            "#EXTM3U\n#PLAYLIST:x\nweird/thing.xyz\n#EXTINF:61,Two\n../B/2.mp3\n"
        );
    });
}

#[test]
fn remove_takes_the_copy_at_its_index() {
    on_the_ui_thread(|| {
        setup(vec![(
            "L.m3u8",
            true,
            b"#EXTM3U\n#EXTINF:1,first\n../A/1.flac\n../B/2.mp3\n#EXTINF:1,second\n../A/1.flac\n",
        )]);
        assert_eq!(tracks_of("L.m3u8"), vec![Some(1), Some(2), Some(1)]);
        playlists::remove(&id("L.m3u8"), 2).unwrap();
        assert_eq!(tracks_of("L.m3u8"), vec![Some(1), Some(2)]);
        assert_eq!(text_of("L.m3u8"), "#EXTM3U\n#EXTINF:1,first\n../A/1.flac\n../B/2.mp3\n");
    });
}

#[test]
fn edit_on_a_changed_file_is_refused_and_reloads() {
    on_the_ui_thread(|| {
        setup(vec![("L.m3u8", true, b"#EXTM3U\n../A/1.flac\n../B/2.mp3\n")]);
        let changed = b"#EXTM3U\n../B/2.mp3\n../A/1.flac\n";
        files().lock().unwrap().files[0].1 = changed.to_vec();
        assert_eq!(playlists::remove(&id("L.m3u8"), 0), Err(Refusal::Changed));
        assert_eq!(files().lock().unwrap().files[0].1, changed);
        assert!(files().lock().unwrap().writes.is_empty());
        assert_eq!(tracks_of("L.m3u8"), vec![Some(2), Some(1)]);
    });
}

#[test]
fn non_utf8_list_is_read_only() {
    on_the_ui_thread(|| {
        setup(vec![("L.m3u", false, b"#EXTM3U\n../A/1.flac\nM\xfcrekkep.mp3\n")]);
        let l = playlists::get(&id("L.m3u")).unwrap();
        assert!(!l.editable);
        assert_eq!(tracks_of("L.m3u"), vec![Some(1), None]);
        assert_eq!(playlists::add(&id("L.m3u"), &[2]), Err(Refusal::ReadOnly));
        assert!(files().lock().unwrap().writes.is_empty());
    });
}

#[test]
fn consent_then_retry() {
    on_the_ui_thread(|| {
        setup(vec![
            ("A.m3u8", false, b"#EXTM3U\n../A/1.flac\n"),
            ("B.m3u8", false, b"#EXTM3U\n../A/1.flac\n"),
        ]);
        files().lock().unwrap().locked = vec![id("A.m3u8"), id("B.m3u8")];
        assert_eq!(playlists::add(&id("A.m3u8"), &[2]), Err(Refusal::Pending));
        assert_eq!(files().lock().unwrap().consents, vec![(id("A.m3u8"), false)]);
        assert_eq!(text_of("A.m3u8"), "#EXTM3U\n../A/1.flac\n");
        files().lock().unwrap().locked.clear();
        playlists::consented(true);
        assert_eq!(text_of("A.m3u8"), "#EXTM3U\n../A/1.flac\n#EXTINF:61,Two\n../B/2.mp3\n");
        assert_eq!(tracks_of("A.m3u8"), vec![Some(1), Some(2)]);

        files().lock().unwrap().locked = vec![id("B.m3u8")];
        assert_eq!(playlists::add(&id("B.m3u8"), &[2]), Err(Refusal::Pending));
        playlists::consented(false);
        assert!(!playlists::get(&id("B.m3u8")).unwrap().editable);
        assert_eq!(playlists::add(&id("B.m3u8"), &[2]), Err(Refusal::ReadOnly));
    });
}

#[test]
fn rename_and_delete() {
    on_the_ui_thread(|| {
        setup(vec![
            ("Eski.m3u8", true, b"#EXTM3U\n"),
            ("Diğer.m3u8", true, b"#EXTM3U\n"),
        ]);
        playlists::rename(&id("Eski.m3u8"), "Yeni").unwrap();
        assert_eq!(files().lock().unwrap().renames, vec![(id("Eski.m3u8"), "Yeni.m3u8".to_string())]);
        assert_eq!(playlists::rename(&id("Eski.m3u8"), "diğer"), Err(Refusal::Exists));
        playlists::delete(&id("Eski.m3u8")).unwrap();
        assert_eq!(files().lock().unwrap().trashed, vec![id("Eski.m3u8")]);
    });
}

#[test]
fn consent_retry_runs_on_the_file_as_it_is() {
    on_the_ui_thread(|| {
        setup(vec![("C1.m3u8", false, b"#EXTM3U\n../A/1.flac\n")]);
        files().lock().unwrap().locked = vec![id("C1.m3u8")];
        assert_eq!(playlists::add(&id("C1.m3u8"), &[2]), Err(Refusal::Pending));
        // another app changed the file while the dialog was up
        files().lock().unwrap().files[0].1 = b"#EXTM3U\n#PLAYLIST:x\n../A/1.flac\n../A/1.flac\n".to_vec();
        files().lock().unwrap().locked.clear();
        playlists::consented(true);
        assert_eq!(
            text_of("C1.m3u8"),
            "#EXTM3U\n#PLAYLIST:x\n../A/1.flac\n../A/1.flac\n#EXTINF:61,Two\n../B/2.mp3\n"
        );
    });
}

#[test]
fn a_second_edit_does_not_replace_a_pending_one() {
    on_the_ui_thread(|| {
        setup(vec![
            ("D1.m3u8", false, b"#EXTM3U\n"),
            ("D2.m3u8", false, b"#EXTM3U\n"),
        ]);
        files().lock().unwrap().locked = vec![id("D1.m3u8"), id("D2.m3u8")];
        assert_eq!(playlists::add(&id("D1.m3u8"), &[1]), Err(Refusal::Pending));
        assert_eq!(playlists::add(&id("D2.m3u8"), &[1]), Err(Refusal::Pending));
        assert_eq!(files().lock().unwrap().consents, vec![(id("D1.m3u8"), false)]);
        files().lock().unwrap().locked.clear();
        playlists::consented(true);
        assert!(text_of("D1.m3u8").contains("../A/1.flac"));
        assert_eq!(text_of("D2.m3u8"), "#EXTM3U\n");
    });
}

#[test]
fn consent_asked_again_after_a_grant_is_read_only() {
    on_the_ui_thread(|| {
        setup(vec![("E1.m3u8", false, b"#EXTM3U\n")]);
        files().lock().unwrap().locked = vec![id("E1.m3u8")];
        assert_eq!(playlists::add(&id("E1.m3u8"), &[1]), Err(Refusal::Pending));
        playlists::consented(true);
        assert!(!playlists::get(&id("E1.m3u8")).unwrap().editable);
        assert_eq!(text_of("E1.m3u8"), "#EXTM3U\n");
    });
}

#[test]
fn trash_consent_only_reloads() {
    on_the_ui_thread(|| {
        setup(vec![("F1.m3u8", false, b"#EXTM3U\n")]);
        files().lock().unwrap().locked = vec![id("F1.m3u8")];
        assert_eq!(playlists::delete(&id("F1.m3u8")), Err(Refusal::Pending));
        assert_eq!(files().lock().unwrap().consents, vec![(id("F1.m3u8"), true)]);
        // (the system's request trashed it)
        files().lock().unwrap().files.clear();
        playlists::consented(true);
        assert!(files().lock().unwrap().trashed.is_empty());
        assert!(playlists::all().is_empty());
    });
}

#[test]
fn read_only_lists_refuse_rename_and_delete() {
    on_the_ui_thread(|| {
        setup(vec![
            ("G1.m3u", false, b"#EXTM3U\nM\xfcrekkep.mp3\n"),
            ("G2.m3u8", false, b"#EXTM3U\n"),
        ]);
        assert_eq!(playlists::rename(&id("G1.m3u"), "Yeni"), Err(Refusal::ReadOnly));
        assert_eq!(playlists::delete(&id("G1.m3u")), Err(Refusal::ReadOnly));
        files().lock().unwrap().locked = vec![id("G2.m3u8")];
        assert_eq!(playlists::add(&id("G2.m3u8"), &[1]), Err(Refusal::Pending));
        playlists::consented(false);
        assert_eq!(playlists::rename(&id("G2.m3u8"), "Yeni"), Err(Refusal::ReadOnly));
        assert_eq!(playlists::delete(&id("G2.m3u8")), Err(Refusal::ReadOnly));
        assert!(files().lock().unwrap().renames.is_empty());
        assert!(files().lock().unwrap().trashed.is_empty());
    });
}

#[test]
fn rename_keeps_the_extension() {
    on_the_ui_thread(|| {
        setup(vec![("H1.m3u", true, b"#EXTM3U\n")]);
        playlists::rename(&id("H1.m3u"), "A/B").unwrap();
        assert_eq!(files().lock().unwrap().renames, vec![(id("H1.m3u"), "A_B.m3u".to_string())]);
    });
}

#[test]
fn a_bom_is_written_back() {
    on_the_ui_thread(|| {
        setup(vec![("L.m3u8", true, b"\xEF\xBB\xBF#EXTM3U\n../A/1.flac\n")]);
        playlists::add(&id("L.m3u8"), &[2]).unwrap();
        let f = files().lock().unwrap();
        let bytes = &f.files.iter().find(|(p, _)| p.name == "L.m3u8").unwrap().1;
        assert_eq!(bytes.as_slice(), "\u{feff}#EXTM3U\n../A/1.flac\n#EXTINF:61,Two\n../B/2.mp3\n".as_bytes());
    });
}

#[test]
fn an_unreadable_list_is_not_editable() {
    on_the_ui_thread(|| {
        setup(vec![("L.m3u8", true, b"#EXTM3U\n")]);
        files().lock().unwrap().unreadable.push(id("L.m3u8"));
        playlists::reload();
        assert!(!playlists::get(&id("L.m3u8")).unwrap().editable);
    });
}

fn cover_of(name: &str) -> playlists::Cover {
    playlists::get(&id(name)).unwrap().cover
}

fn add_picture(path: &str, bytes: &[u8]) {
    files().lock().unwrap().pictures.push((path.into(), bytes.to_vec()));
}

#[test]
fn collage_takes_first_four_distinct_albums() {
    on_the_ui_thread(|| {
        install_bridge(Box::leak(Box::new(FakeBridge)));
        let t = |id: i64, album: i64| Track { album_id: album, ..track(id, &format!("Music/X/{id}.mp3"), "t", None) };
        tini::library::install_library(Library::new(vec![t(1, 10), t(2, 10), t(3, 20), t(4, 30), t(5, 40), t(6, 50)]));
        *files().lock().unwrap() = Files {
            files: vec![(
                PlaylistFile { id: id("C.m3u8"), name: "C.m3u8".into(), own: true },
                b"#EXTM3U\n../X/1.mp3\n../X/2.mp3\n../Gone/g.mp3\n../X/3.mp3\n../X/4.mp3\n../X/5.mp3\n../X/6.mp3\n"
                    .to_vec(),
            )],
            ..Files::default()
        };
        playlists::reload();
        let uri = |i: i64| format!("content://media/external/audio/media/{i}");
        assert_eq!(
            cover_of("C.m3u8"),
            playlists::Cover::Albums(vec![(10, uri(1)), (20, uri(3)), (30, uri(4)), (40, uri(5))])
        );
    });
}

#[test]
fn picked_picture_is_saved_and_linked() {
    on_the_ui_thread(|| {
        setup(vec![("Yol.m3u8", true, b"#EXTM3U\n../A/1.flac\n")]);
        playlists::choose_cover(&id("Yol.m3u8"));
        assert_eq!(files().lock().unwrap().picks, 1);
        playlists::picked(Picked::Jpeg(b"jpegbytes".to_vec()));
        let f = files().lock().unwrap();
        assert_eq!(f.pictures, vec![("Pictures/Tını/Listeler/Yol.jpg".to_string(), b"jpegbytes".to_vec())]);
        drop(f);
        assert_eq!(text_of("Yol.m3u8"), "#EXTM3U\n#EXTIMG:../../Pictures/Tını/Listeler/Yol.jpg\n../A/1.flac\n");
        let playlists::Cover::Picture(p) = cover_of("Yol.m3u8") else { panic!("not a picture") };
        assert_eq!(std::fs::read(p).unwrap(), b"jpegbytes");
    });
}

#[test]
fn unreadable_picture_falls_back_to_albums() {
    on_the_ui_thread(|| {
        setup(vec![(
            "Yol.m3u8",
            true,
            "#EXTM3U\n#EXTIMG:../../Pictures/Tını/Listeler/Yol.jpg\n../A/1.flac\n".as_bytes(),
        )]);
        assert!(matches!(cover_of("Yol.m3u8"), playlists::Cover::Albums(a) if a.len() == 1));
        assert!(text_of("Yol.m3u8").contains("#EXTIMG:"));
        // (and a readable one is used)
        add_picture("Pictures/Tını/Listeler/Yol.jpg", b"pic");
        playlists::reload();
        assert!(matches!(cover_of("Yol.m3u8"), playlists::Cover::Picture(_)));
    });
}

#[test]
fn remove_cover_drops_line_and_trashes_own_picture() {
    on_the_ui_thread(|| {
        setup(vec![(
            "Yol.m3u8",
            true,
            "#EXTM3U\n#EXTIMG:../../Pictures/Tını/Listeler/Yol.jpg\n../A/1.flac\n".as_bytes(),
        )]);
        add_picture("Pictures/Tını/Listeler/Yol.jpg", b"pic");
        playlists::remove_cover(&id("Yol.m3u8")).unwrap();
        assert_eq!(text_of("Yol.m3u8"), "#EXTM3U\n../A/1.flac\n");
        assert_eq!(files().lock().unwrap().trashed_pictures, vec!["Pictures/Tını/Listeler/Yol.jpg".to_string()]);
        assert!(matches!(cover_of("Yol.m3u8"), playlists::Cover::Albums(_)));
    });
}

#[test]
fn rename_moves_the_picture() {
    on_the_ui_thread(|| {
        setup(vec![(
            "Eski.m3u8",
            true,
            "#EXTM3U\n#EXTIMG:../../Pictures/Tını/Listeler/Eski.jpg\n../A/1.flac\n".as_bytes(),
        )]);
        add_picture("Pictures/Tını/Listeler/Eski.jpg", b"pic");
        playlists::rename(&id("Eski.m3u8"), "Yeni").unwrap();
        let f = files().lock().unwrap();
        assert_eq!(
            f.renamed_pictures,
            vec![("Pictures/Tını/Listeler/Eski.jpg".to_string(), "Pictures/Tını/Listeler/Yeni.jpg".to_string())]
        );
        drop(f);
        assert_eq!(text_of("Eski.m3u8"), "#EXTM3U\n#EXTIMG:../../Pictures/Tını/Listeler/Yeni.jpg\n../A/1.flac\n");
    });
}

#[test]
fn delete_trashes_the_picture() {
    on_the_ui_thread(|| {
        setup(vec![(
            "Yol.m3u8",
            true,
            "#EXTM3U\n#EXTIMG:../../Pictures/Tını/Listeler/Yol.jpg\n../A/1.flac\n".as_bytes(),
        )]);
        add_picture("Pictures/Tını/Listeler/Yol.jpg", b"pic");
        playlists::delete(&id("Yol.m3u8")).unwrap();
        assert_eq!(files().lock().unwrap().trashed_pictures, vec!["Pictures/Tını/Listeler/Yol.jpg".to_string()]);
    });
}

#[test]
fn foreign_picture_is_never_touched() {
    on_the_ui_thread(|| {
        let foreign = "#EXTM3U\n#EXTIMG:../../Pictures/other.jpg\n../A/1.flac\n".as_bytes();
        setup(vec![("Yol.m3u8", true, foreign), ("Z.m3u8", true, foreign)]);
        add_picture("Pictures/other.jpg", b"pic");
        playlists::remove_cover(&id("Yol.m3u8")).unwrap();
        assert_eq!(text_of("Yol.m3u8"), "#EXTM3U\n../A/1.flac\n");
        assert!(files().lock().unwrap().trashed_pictures.is_empty());
        // (nor renamed or trashed with the list)
        playlists::rename(&id("Z.m3u8"), "Yeni").unwrap();
        assert!(text_of("Z.m3u8").contains("#EXTIMG:../../Pictures/other.jpg"));
        playlists::delete(&id("Z.m3u8")).unwrap();
        let f = files().lock().unwrap();
        assert!(f.trashed_pictures.is_empty() && f.renamed_pictures.is_empty());
    });
}

#[test]
fn picked_none_changes_nothing() {
    on_the_ui_thread(|| {
        setup(vec![("Yol.m3u8", true, b"#EXTM3U\n../A/1.flac\n")]);
        playlists::choose_cover(&id("Yol.m3u8"));
        let told = tini::ui::shell::messages_told();
        playlists::picked(Picked::Cancelled);
        assert_eq!(tini::ui::shell::messages_told(), told, "a cancel says nothing");
        let f = files().lock().unwrap();
        assert!(f.saved_pictures.is_empty() && f.writes.is_empty());
    });
}

#[test]
fn an_unreadable_pick_is_told() {
    on_the_ui_thread(|| {
        setup(vec![("Yol.m3u8", true, b"#EXTM3U\n../A/1.flac\n")]);
        playlists::choose_cover(&id("Yol.m3u8"));
        let told = tini::ui::shell::messages_told();
        playlists::picked(Picked::Failed);
        assert_eq!(tini::ui::shell::messages_told(), told + 1);
        let f = files().lock().unwrap();
        assert!(f.saved_pictures.is_empty() && f.writes.is_empty());
    });
}

#[test]
fn refused_consent_takes_the_chosen_picture_back() {
    on_the_ui_thread(|| {
        setup(vec![("Rf.m3u8", false, b"#EXTM3U\n../A/1.flac\n")]);
        files().lock().unwrap().locked.push(id("Rf.m3u8"));
        playlists::choose_cover(&id("Rf.m3u8"));
        playlists::picked(Picked::Jpeg(b"jpg".to_vec()));
        assert_eq!(files().lock().unwrap().saved_pictures.len(), 1);
        playlists::consented(false);
        let f = files().lock().unwrap();
        assert_eq!(f.trashed_pictures, vec!["Pictures/Tını/Listeler/Rf.jpg".to_string()]);
        assert!(f.pictures.is_empty());
        drop(f);
        assert_eq!(text_of("Rf.m3u8"), "#EXTM3U\n../A/1.flac\n");
        assert!(!playlists::get(&id("Rf.m3u8")).unwrap().has_picture_line);
    });
}

#[test]
fn nothing_is_saved_while_another_consent_waits() {
    on_the_ui_thread(|| {
        setup(vec![("PA.m3u8", false, b"#EXTM3U\n"), ("PB.m3u8", true, b"#EXTM3U\n")]);
        files().lock().unwrap().locked.push(id("PA.m3u8"));
        assert_eq!(playlists::add(&id("PA.m3u8"), &[1]), Err(Refusal::Pending));
        let told = tini::ui::shell::messages_told();
        // (refused before the picker opens, as the picker's answer would be)
        playlists::choose_cover(&id("PB.m3u8"));
        assert_eq!(tini::ui::shell::messages_told(), told + 1);
        playlists::picked(Picked::Jpeg(b"jpg".to_vec()));
        let f = files().lock().unwrap();
        assert_eq!(f.picks, 0);
        assert!(f.saved_pictures.is_empty() && f.pictures.is_empty());
        drop(f);
        assert_eq!(text_of("PB.m3u8"), "#EXTM3U\n");
        playlists::consented(false);
    });
}

#[test]
fn rename_puts_the_picture_back_when_the_line_cannot_be_rewritten() {
    on_the_ui_thread(|| {
        setup(vec![(
            "Eski.m3u8",
            true,
            "#EXTM3U\n#EXTIMG:../../Pictures/Tını/Listeler/Eski.jpg\n../A/1.flac\n".as_bytes(),
        )]);
        add_picture("Pictures/Tını/Listeler/Eski.jpg", b"pic");
        // (the rename leaves the list needing consent for the rewrite)
        files().lock().unwrap().locked.push(id("Eski.m3u8"));
        playlists::rename(&id("Eski.m3u8"), "Yeni").unwrap();
        let f = files().lock().unwrap();
        assert_eq!(
            f.renamed_pictures,
            vec![
                ("Pictures/Tını/Listeler/Eski.jpg".to_string(), "Pictures/Tını/Listeler/Yeni.jpg".to_string()),
                ("Pictures/Tını/Listeler/Yeni.jpg".to_string(), "Pictures/Tını/Listeler/Eski.jpg".to_string()),
            ]
        );
        assert_eq!(f.pictures[0].0, "Pictures/Tını/Listeler/Eski.jpg");
    });
}

#[test]
fn a_list_knows_it_has_a_picture_line() {
    on_the_ui_thread(|| {
        setup(vec![
            ("A.m3u8", true, "#EXTM3U\n#EXTIMG:../../Pictures/x.jpg\n".as_bytes()),
            ("B.m3u8", true, b"#EXTM3U\n"),
        ]);
        assert!(playlists::get(&id("A.m3u8")).unwrap().has_picture_line);
        assert!(!playlists::get(&id("B.m3u8")).unwrap().has_picture_line);
    });
}

#[test]
fn edits_do_not_read_the_pictures_again() {
    on_the_ui_thread(|| {
        let covered = "#EXTM3U\n#EXTIMG:../../Pictures/Tını/Listeler/Yol.jpg\n../A/1.flac\n../B/2.mp3\n";
        let other = "#EXTM3U\n#EXTIMG:../../Pictures/Tını/Listeler/Ev.jpg\n../A/1.flac\n";
        setup(vec![("Yol.m3u8", true, covered.as_bytes()), ("Ev.m3u8", true, other.as_bytes())]);
        add_picture("Pictures/Tını/Listeler/Yol.jpg", b"pic");
        add_picture("Pictures/Tını/Listeler/Ev.jpg", b"ev");
        playlists::set(playlists::load(&tini::library::library()));
        assert!(matches!(cover_of("Yol.m3u8"), playlists::Cover::Picture(_)));
        let before = files().lock().unwrap().image_reads;
        playlists::add(&id("Yol.m3u8"), &[1]).unwrap();
        playlists::move_entry(&id("Yol.m3u8"), 0, 1).unwrap();
        playlists::remove(&id("Yol.m3u8"), 2).unwrap();
        playlists::add(&id("Ev.m3u8"), &[2]).unwrap();
        assert_eq!(files().lock().unwrap().image_reads, before, "no picture read again");
        assert!(matches!(cover_of("Yol.m3u8"), playlists::Cover::Picture(_)));
        assert!(matches!(cover_of("Ev.m3u8"), playlists::Cover::Picture(_)));
        // (a picture Tını changes itself is read again)
        playlists::choose_cover(&id("Yol.m3u8"));
        playlists::picked(Picked::Jpeg(b"new".to_vec()));
        let playlists::Cover::Picture(p) = cover_of("Yol.m3u8") else { panic!("not a picture") };
        assert_eq!(std::fs::read(p).unwrap(), b"new");
    });
}

#[test]
fn remove_cover_refused_tells_nothing_itself() {
    on_the_ui_thread(|| {
        setup(vec![("RO.m3u", false, b"#EXTM3U\n#EXTIMG:../../Pictures/x.jpg\nM\xfcrekkep.mp3\n")]);
        let told = tini::ui::shell::messages_told();
        // (the menu that asked tells the refusal, once)
        assert_eq!(playlists::remove_cover(&id("RO.m3u")), Err(Refusal::ReadOnly));
        assert_eq!(tini::ui::shell::messages_told(), told);
    });
}

#[test]
fn a_rename_of_case_only_takes_the_list_and_its_picture() {
    on_the_ui_thread(|| {
        setup(vec![("Yol.m3u8", true, "#EXTM3U\n#EXTIMG:../../Pictures/Tını/Listeler/Yol.jpg\n../A/1.flac\n".as_bytes())]);
        add_picture("Pictures/Tını/Listeler/Yol.jpg", b"pic");
        files().lock().unwrap().case_insensitive = true;
        playlists::rename(&id("Yol.m3u8"), "yol").unwrap();
        let f = files().lock().unwrap();
        assert_eq!(f.files[0].0.name, "yol.m3u8");
        assert_eq!(f.pictures, vec![("Pictures/Tını/Listeler/yol.jpg".to_string(), b"pic".to_vec())]);
        drop(f);
        assert_eq!(text_of("yol.m3u8"), "#EXTM3U\n#EXTIMG:../../Pictures/Tını/Listeler/yol.jpg\n../A/1.flac\n");
        assert_eq!(playlists::get(&id("Yol.m3u8")).unwrap().name, "yol");
    });
}

#[test]
fn a_case_only_rename_whose_line_write_fails_puts_the_picture_back_through_a_name_of_its_own() {
    on_the_ui_thread(|| {
        setup(vec![("Yol.m3u8", true, "#EXTM3U\n#EXTIMG:../../Pictures/Tını/Listeler/Yol.jpg\n../A/1.flac\n".as_bytes())]);
        add_picture("Pictures/Tını/Listeler/Yol.jpg", b"pic");
        {
            let mut f = files().lock().unwrap();
            f.case_insensitive = true;
            f.fail_writes = true;
        }
        let _ = playlists::rename(&id("Yol.m3u8"), "yol");
        let f = files().lock().unwrap();
        assert_eq!(f.pictures, vec![("Pictures/Tını/Listeler/Yol.jpg".to_string(), b"pic".to_vec())]);
        drop(f);
        assert!(text_of("yol.m3u8").contains("Listeler/Yol.jpg"));
    });
}

#[test]
fn a_case_only_rename_whose_second_step_fails_puts_the_picture_back() {
    on_the_ui_thread(|| {
        setup(vec![("Yol.m3u8", true, "#EXTM3U\n#EXTIMG:../../Pictures/Tını/Listeler/Yol.jpg\n../A/1.flac\n".as_bytes())]);
        add_picture("Pictures/Tını/Listeler/Yol.jpg", b"pic");
        {
            let mut f = files().lock().unwrap();
            f.case_insensitive = true;
            f.fail_picture_names = vec!["Pictures/Tını/Listeler/yol.jpg".to_string()];
        }
        let _ = playlists::rename(&id("Yol.m3u8"), "yol");
        let f = files().lock().unwrap();
        assert_eq!(f.pictures, vec![("Pictures/Tını/Listeler/Yol.jpg".to_string(), b"pic".to_vec())]);
    });
}
