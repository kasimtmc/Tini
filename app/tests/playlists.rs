//! The playlists' state and edits over the bridge: a fake bridge keeps the files and records what it was asked. Its
//! own process: the tests run one after the other on one UI thread (KompozR's).

use kompoz::test::on_the_ui_thread;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use tini::platform::{Bridge, Permission, PlaylistFile, Written, install_bridge};
use tini::playlists::{self, Refusal};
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
        files().lock().unwrap().renames.push((id.into(), name.into()));
        Written::Done(id.into())
    }
    fn trash_playlist(&self, id: &str) -> Written {
        if files().lock().unwrap().locked.iter().any(|l| l == id) {
            return Written::NeedsConsent;
        }
        files().lock().unwrap().trashed.push(id.into());
        Written::Done(id.into())
    }
    fn ask_consent(&self, id: &str, trash: bool) {
        files().lock().unwrap().consents.push((id.into(), trash));
    }
}

fn track(id: i64, path: &str, title: &str, artist: Option<&str>) -> Track {
    Track {
        id,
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
    playlists::reload();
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
