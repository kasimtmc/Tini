//! The tags model: a file's fields read, an edit applied (only its touched fields), what an album's files share, and
//! the editor's text rules — over KompozR's audio tags and its samples (`tests/data`).

use std::path::{Path, PathBuf};

use kompoz::audio_tags::{AudioTags, PictureType, SaveOutcome};
use tini::tags::{self, Edit, Fields};
use tini_library::Track;

/// A sample copied into a fresh folder of one test.
fn sample(name: &str, test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tini-tags-test-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let to = dir.join(name);
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name), &to).unwrap();
    to
}

fn edited(path: &Path, edit: &Edit) -> SaveOutcome {
    let mut t = AudioTags::read(path).unwrap();
    tags::apply(&mut t, edit);
    t.save(path).unwrap()
}

fn fields(path: &Path) -> (Fields, Option<Vec<u8>>) {
    tags::read_fields(&AudioTags::read(path).unwrap())
}

/// A JPEG's header as the picker gives it (already scaled: 1000 × 500 from a 2000 × 1000 picture): SOI, JFIF,
/// a baseline frame of that size, EOI.
fn jpeg() -> Vec<u8> {
    let mut b = vec![0xFF, 0xD8];
    b.extend([0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0]);
    b.extend([0xFF, 0xC0, 0x00, 0x0B, 8, 0x01, 0xF4, 0x03, 0xE8, 1, 1, 0x11, 0]);
    b.extend([0xFF, 0xD9]);
    b
}

#[test]
fn round_trip_title_on_flac_mp3_m4a() {
    for name in ["tone.flac", "tone-v24.mp3", "tone.m4a"] {
        let path = sample(name, &format!("round-trip-{name}"));
        let (before, _) = fields(&path);
        assert!(before.artist.is_some(), "{name}");
        let outcome = edited(&path, &Edit { title: Some(Some("Yeni".into())), ..Edit::default() });
        assert_ne!(outcome, SaveOutcome::Unchanged, "{name}");
        let (after, _) = fields(&path);
        assert_eq!(after.title.as_deref(), Some("Yeni"), "{name}");
        assert_eq!(after, Fields { title: Some("Yeni".into()), ..before }, "{name}");
    }
}

#[test]
fn read_fields_reads_every_field() {
    let path = sample("tone.flac", "read-fields");
    let (f, cover) = fields(&path);
    assert_eq!(
        f,
        Fields {
            title: Some("Şarkı Türkçe".into()),
            artist: Some("Işıl Ğüneş".into()),
            album: Some("Çağ".into()),
            album_artist: Some("Öykü".into()),
            genre: Some("Türk Sanat Müziği".into()),
            track: Some(3),
            track_total: Some(12),
            disc: Some(1),
            disc_total: Some(2),
            year: Some(1987),
        }
    );
    assert!(cover.is_some_and(|c| !c.is_empty()));
}

#[test]
fn untouched_fields_not_written() {
    for name in ["tone.flac", "tone-v24.mp3", "tone.m4a"] {
        let path = sample(name, &format!("untouched-{name}"));
        let before = std::fs::read(&path).unwrap();
        assert_eq!(edited(&path, &Edit::default()), SaveOutcome::Unchanged, "{name}");
        assert_eq!(std::fs::read(&path).unwrap(), before, "{name}");
    }
}

#[test]
fn touched_fields_only_are_set() {
    let path = sample("tone.flac", "touched-only");
    let (before, _) = fields(&path);
    edited(&path, &Edit { genre: Some(Some("Pop".into())), track: Some(Some(5)), year: Some(Some(2001)), ..Edit::default() });
    let (after, _) = fields(&path);
    assert_eq!(after, Fields { genre: Some("Pop".into()), track: Some(5), year: Some(2001), ..before });
}

#[test]
fn cleared_field_is_removed() {
    for name in ["tone.flac", "tone-v24.mp3", "tone.m4a"] {
        let path = sample(name, &format!("cleared-{name}"));
        let (before, _) = fields(&path);
        edited(&path, &Edit { genre: Some(None), album_artist: Some(None), disc: Some(None), ..Edit::default() });
        let (after, _) = fields(&path);
        assert_eq!(after.genre, None, "{name}");
        assert_eq!(after.album_artist, None, "{name}");
        assert_eq!(after.disc, None, "{name}");
        assert_eq!(after.title, before.title, "{name}");
        // (removed, not written empty)
        let raw = AudioTags::read(&path).unwrap();
        assert!(raw.get_all(kompoz::audio_tags::TagKey::Genre).is_empty(), "{name}");
    }
}

#[test]
fn cleared_disc_number_keeps_its_total() {
    for name in ["tone.flac", "tone-v24.mp3", "tone.m4a"] {
        let path = sample(name, &format!("cleared-disc-{name}"));
        edited(&path, &Edit { disc: Some(None), ..Edit::default() });
        let (after, _) = fields(&path);
        assert_eq!((after.disc, after.disc_total), (None, Some(2)), "{name}");
        // (as the file has it, not only as Tını reads it)
        let t = AudioTags::read(&path).unwrap();
        assert_eq!((t.disc_number(), t.disc_total()), (None, Some(2)), "{name}");
    }
}

#[test]
fn cover_set_and_removed() {
    for name in ["tone.flac", "tone-v24.mp3", "tone.m4a"] {
        let path = sample(name, &format!("cover-{name}"));
        edited(&path, &Edit { cover: Some(Some(jpeg())), ..Edit::default() });
        let t = AudioTags::read(&path).unwrap();
        let front: Vec<_> = t.pictures().into_iter().filter(|p| p.picture_type == PictureType::FrontCover).collect();
        assert_eq!(front.len(), 1, "{name}");
        assert_eq!(front[0].mime_type, "image/jpeg", "{name}");
        assert_eq!(front[0].data, jpeg(), "{name}");
        assert_eq!(tags::read_fields(&t).1, Some(jpeg()), "{name}");

        edited(&path, &Edit { cover: Some(None), ..Edit::default() });
        let t = AudioTags::read(&path).unwrap();
        assert!(t.pictures().iter().all(|p| p.picture_type != PictureType::FrontCover), "{name}");
        assert_eq!(tags::read_fields(&t).1, None, "{name}");
    }
}

#[test]
fn shared_marks_differing_fields() {
    let a = Fields { album: Some("A".into()), genre: Some("Pop".into()), year: Some(1990), ..Fields::default() };
    let b = Fields { album: Some("A".into()), genre: Some("Rock".into()), year: Some(1990), ..Fields::default() };
    let s = tags::shared(&[a, b]);
    assert_eq!(s.album, Some(Some("A".into())));
    assert_eq!(s.genre, None);
    assert_eq!(s.year, Some(Some(1990)));
    // (every file without one agrees: none)
    assert_eq!(s.album_artist, Some(None));
}

#[test]
fn parse_number_rules() {
    assert_eq!(tags::parse_number(""), Ok(None));
    assert_eq!(tags::parse_number("   "), Ok(None));
    assert_eq!(tags::parse_number("7"), Ok(Some(7)));
    assert_eq!(tags::parse_number(" 3 "), Ok(Some(3)));
    assert_eq!(tags::parse_number("0"), Err(()));
    assert_eq!(tags::parse_number("x"), Err(()));
    assert_eq!(tags::parse_number("-2"), Err(()));
    assert_eq!(tags::parse_number("+2"), Err(()));
    assert_eq!(tags::parse_number("3/12"), Err(()));
    assert_eq!(tags::parse_number("99999999999"), Err(()));
}

#[test]
fn text_edit_rules() {
    let old = Some("Pop".to_string());
    assert_eq!(tags::text_edit(&old, "Pop"), None);
    assert_eq!(tags::text_edit(&old, "  Pop "), None);
    assert_eq!(tags::text_edit(&old, "Rock"), Some(Some("Rock".into())));
    assert_eq!(tags::text_edit(&old, " Rock "), Some(Some("Rock".into())));
    assert_eq!(tags::text_edit(&old, ""), Some(None));
    assert_eq!(tags::text_edit(&old, "  "), Some(None));
    assert_eq!(tags::text_edit(&None, ""), None);
    assert_eq!(tags::text_edit(&None, "Caz"), Some(Some("Caz".into())));
}

fn track(name: &str, mime: &str) -> Track {
    Track { name: name.into(), path: format!("Music/{name}"), mime: mime.into(), ..Track::default() }
}

#[test]
fn may_edit_by_format() {
    assert!(tags::may_edit(&track("a.flac", "audio/flac")));
    assert!(!tags::may_edit(&track("a.mka", "audio/x-matroska")));
    assert!(tags::may_edit(&track("a.mp3", "audio/mpeg")));
    assert!(tags::may_edit(&track("a.ogg", "audio/ogg")));
    assert!(tags::may_edit(&track("a.opus", "audio/ogg")));
    assert!(tags::may_edit(&track("a.m4a", "audio/mp4")));
    assert!(tags::may_edit(&track("a.wav", "audio/x-wav")));
    assert!(tags::may_edit(&track("a.aiff", "audio/x-aiff")));
    assert!(!tags::may_edit(&track("a.wv", "audio/x-wavpack")));
    assert!(!tags::may_edit(&track("a.dsf", "audio/x-dsf")));
    // (a name without an extension: its MIME type decides)
    assert!(tags::may_edit(&track("a", "audio/flac")));
    assert!(!tags::may_edit(&track("a", "audio/x-matroska")));
}

// ---- opening, consent, saving and the rescan (over a fake bridge whose tracks are temp copies of the samples) ----

use kompoz::test::on_the_ui_thread;
use std::sync::{Mutex, OnceLock};
use tini::picker::{self, Picked};
use tini::platform::{Bridge, Permission, PlaylistFile, TrackFile, Written, install_bridge};
use tini::tags::TagsMessage;
use tini::ui::shell::{Message, waiting_message};
use tini_library::Library;

#[derive(Default)]
struct Platform {
    /// The tracks' files, by uri.
    files: Vec<(String, PathBuf)>,
    /// What each open asked: (uri, write).
    opened: Vec<(String, bool)>,
    consents: Vec<Vec<String>>,
    /// The user's answer to the consent dialog.
    deny: bool,
    rescans: Vec<Vec<String>>,
    picks: usize,
    /// The playlist files (for the picker's routing) and the pictures saved.
    lists: Vec<(PlaylistFile, Vec<u8>)>,
    pictures: Vec<(String, Vec<u8>)>,
    /// The covers asked of the platform, by album id (each answered with a picture).
    covers_asked: Vec<i64>,
    /// Files handed over as descriptors instead of paths; `bad_fd`: a descriptor that isn't one (-1).
    use_fds: bool,
    bad_fd: bool,
    /// An open for writing of this uri panics.
    panic_on: Option<String>,
    /// The consent asked is never answered (the user left the dialog).
    unanswered: bool,
}

/// While set, an open for writing waits (a save kept busy).
static HOLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn platform() -> &'static Mutex<Platform> {
    static P: OnceLock<Mutex<Platform>> = OnceLock::new();
    P.get_or_init(|| Mutex::new(Platform::default()))
}

fn cache() -> PathBuf {
    std::env::temp_dir().join(format!("tini-tags-cache-{}", std::process::id()))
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
    fn cover(&self, album_id: i64, _: &str, _: u32, out: &Path) -> bool {
        platform().lock().unwrap().covers_asked.push(album_id);
        std::fs::write(out, b"art").is_ok()
    }
    fn cache_dir(&self) -> PathBuf {
        cache()
    }
    fn data_dir(&self) -> PathBuf {
        cache()
    }
    fn open_track(&self, uri: &str, write: bool) -> Option<TrackFile> {
        while write && HOLD.load(std::sync::atomic::Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let mut p = platform().lock().unwrap();
        p.opened.push((uri.to_string(), write));
        if write && p.panic_on.as_deref() == Some(uri) {
            drop(p);
            panic!("the platform broke");
        }
        if p.bad_fd {
            return Some(TrackFile::Fd(-1));
        }
        let path = p.files.iter().find(|(u, _)| u == uri).map(|(_, path)| path.clone())?;
        if p.use_fds {
            use std::os::fd::IntoRawFd;
            let f = std::fs::OpenOptions::new().read(true).write(write).open(&path).ok()?;
            return Some(TrackFile::Fd(f.into_raw_fd()));
        }
        Some(TrackFile::Path(path))
    }
    fn ask_tags_consent(&self, uris: &[String]) {
        let (deny, unanswered) = {
            let mut p = platform().lock().unwrap();
            p.consents.push(uris.to_vec());
            (p.deny, p.unanswered)
        };
        if !unanswered {
            tags::consented(!deny);
        }
    }
    fn rescan(&self, uris: &[String]) {
        platform().lock().unwrap().rescans.push(uris.to_vec());
    }
    fn pick_image(&self) {
        platform().lock().unwrap().picks += 1;
    }
    fn playlists(&self) -> Vec<PlaylistFile> {
        platform().lock().unwrap().lists.iter().map(|(f, _)| f.clone()).collect()
    }
    fn read_playlist(&self, id: &str) -> Option<Vec<u8>> {
        platform().lock().unwrap().lists.iter().find(|(f, _)| f.id == id).map(|(_, b)| b.clone())
    }
    fn write_playlist(&self, id: Option<&str>, _: &str, text: &str) -> Written {
        let mut p = platform().lock().unwrap();
        let Some(l) = p.lists.iter_mut().find(|(f, _)| Some(f.id.as_str()) == id) else { return Written::Failed };
        l.1 = text.as_bytes().to_vec();
        Written::Done(l.0.id.clone())
    }
    fn read_image(&self, path: &str) -> Option<Vec<u8>> {
        platform().lock().unwrap().pictures.iter().find(|(p, _)| p == path).map(|(_, b)| b.clone())
    }
    fn save_image(&self, path: &str, jpeg: &[u8]) -> Written {
        let mut p = platform().lock().unwrap();
        p.pictures.retain(|(x, _)| x != path);
        p.pictures.push((path.to_string(), jpeg.to_vec()));
        Written::Done(path.to_string())
    }
}

fn uri(id: i64) -> String {
    format!("content://media/external/audio/media/{id}")
}

fn local(id: i64, album_id: i64, name: &str) -> Track {
    Track { id, album_id, uri: uri(id), name: name.into(), path: format!("Music/{name}"), ..Track::default() }
}

/// A fresh platform whose tracks 1 (FLAC) and 2 (MP3) are album 10's, 3 (M4A) album 20's, 4 a text file, 5 another
/// device's track; each a copy of its sample in the test's own folder (`files`: uri → path).
fn setup(test: &str) -> Vec<PathBuf> {
    install_bridge(Box::leak(Box::new(FakeBridge)));
    tini::library::install_library(Library::new(vec![
        local(1, 10, "tone.flac"),
        local(2, 10, "tone-v24.mp3"),
        local(3, 20, "tone.m4a"),
        local(4, 30, "notes.txt"),
        Track {
            id: 5,
            album_id: 40,
            uri: tini_konrul::remote_uri("laptop", &serde_json::json!(5)),
            name: "tone.flac".into(),
            ..Track::default()
        },
    ]));
    let flac = sample("tone.flac", &format!("{test}-1"));
    let mp3 = sample("tone-v24.mp3", &format!("{test}-2"));
    let m4a = sample("tone.m4a", &format!("{test}-3"));
    let txt = flac.with_file_name("notes.txt");
    std::fs::write(&txt, b"not audio").unwrap();
    let paths = vec![flac, mp3, m4a, txt];
    *platform().lock().unwrap() = Platform {
        files: paths.iter().enumerate().map(|(i, p)| (uri(i as i64 + 1), p.clone())).collect(),
        ..Platform::default()
    };
    paths
}

fn genre(path: &Path) -> Option<String> {
    fields(path).0.genre
}

fn pop() -> Edit {
    Edit { genre: Some(Some("Pop".into())), ..Edit::default() }
}

#[test]
fn save_one_track_writes_and_rescans() {
    on_the_ui_thread(|| {
        let paths = setup("save-one");
        let opened = tags::open(&[1]).expect("opened");
        assert_eq!(opened.ids, vec![1]);
        assert_eq!(opened.fields[0].genre.as_deref(), Some("Türk Sanat Müziği"));
        assert!(opened.cover.is_some());
        tags::save(&[1], pop());
        tags::wait_saved();
        assert_eq!(genre(&paths[0]).as_deref(), Some("Pop"));
        let p = platform().lock().unwrap();
        assert_eq!(p.consents, vec![vec![uri(1)]]);
        assert_eq!(p.rescans, vec![vec![uri(1)]]);
        assert!(p.opened.contains(&(uri(1), true)));
    });
}

#[test]
fn album_save_writes_every_file_and_one_consent() {
    on_the_ui_thread(|| {
        let paths = setup("album-save");
        let opened = tags::open(&[1, 2, 3]).expect("opened");
        assert_eq!(opened.fields.len(), 3);
        let told = tini::ui::shell::messages_told();
        tags::save(&[1, 2, 3], pop());
        tags::wait_saved();
        for p in &paths[..3] {
            assert_eq!(genre(p).as_deref(), Some("Pop"));
        }
        let p = platform().lock().unwrap();
        assert_eq!(p.consents, vec![vec![uri(1), uri(2), uri(3)]]);
        assert_eq!(p.rescans, vec![vec![uri(1), uri(2), uri(3)]]);
        assert_eq!(tini::ui::shell::messages_told(), told);
    });
}

#[test]
fn denied_consent_writes_nothing() {
    on_the_ui_thread(|| {
        let paths = setup("denied");
        platform().lock().unwrap().deny = true;
        let before = std::fs::read(&paths[0]).unwrap();
        let told = tini::ui::shell::messages_told();
        tags::save(&[1, 2], pop());
        tags::wait_saved();
        assert_eq!(std::fs::read(&paths[0]).unwrap(), before);
        let p = platform().lock().unwrap();
        assert!(p.rescans.is_empty());
        assert!(p.opened.iter().all(|(_, write)| !write));
        assert_eq!(tini::ui::shell::messages_told(), told + 1);
        assert_eq!(waiting_message(), Some(Message::Tags(TagsMessage::Refused)));
    });
}

#[test]
fn failure_midway_keeps_earlier_and_rescans_them() {
    on_the_ui_thread(|| {
        let paths = setup("midway");
        // (the second file can't be read any more)
        std::fs::write(&paths[1], b"broken").unwrap();
        let told = tini::ui::shell::messages_told();
        tags::save(&[1, 2, 3], pop());
        tags::wait_saved();
        assert_eq!(genre(&paths[0]).as_deref(), Some("Pop"));
        assert_ne!(genre(&paths[2]).as_deref(), Some("Pop"));
        let p = platform().lock().unwrap();
        assert_eq!(p.rescans, vec![vec![uri(1)]]);
        assert!(!p.opened.contains(&(uri(3), true)));
        assert_eq!(tini::ui::shell::messages_told(), told + 1);
        assert_eq!(waiting_message(), Some(Message::Tags(TagsMessage::Failed)));
    });
}

#[test]
fn covers_forgotten_after_save() {
    on_the_ui_thread(|| {
        setup("covers");
        let dir = cache().join("covers");
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["10-300.jpg", "10-96.jpg", "20-300.jpg", "-10-300.jpg"] {
            std::fs::write(dir.join(f), b"jpeg").unwrap();
        }
        // (known to the cache before the save)
        assert!(tini::library::cover_path(10, &uri(1), 300).is_some());
        tags::save(&[1], Edit { cover: Some(None), ..Edit::default() });
        tags::wait_saved();
        assert!(!dir.join("10-300.jpg").exists());
        assert!(!dir.join("10-96.jpg").exists());
        assert!(dir.join("20-300.jpg").exists());
        assert!(dir.join("-10-300.jpg").exists());
        // (asked of the platform again, which has none here)
        assert!(tini::library::cover_path(10, &uri(1), 300).is_none());
    });
}

#[test]
fn unsupported_file_not_opened() {
    on_the_ui_thread(|| {
        setup("unsupported");
        assert!(tags::open(&[4]).is_none());
        assert!(tags::open(&[1, 4]).is_none());
        // (a file the platform can't open)
        platform().lock().unwrap().files.clear();
        assert!(tags::open(&[1]).is_none());
        assert!(tags::open(&[]).is_none());
    });
}

#[test]
fn other_device_track_not_opened() {
    on_the_ui_thread(|| {
        setup("other-device");
        assert!(tags::open(&[5]).is_none());
        // (nor one the phone's library doesn't have)
        assert!(tags::open(&[99]).is_none());
        assert!(platform().lock().unwrap().opened.is_empty());
        tags::save(&[5], pop());
        tags::wait_saved();
        let p = platform().lock().unwrap();
        assert!(p.consents.is_empty());
        assert!(p.opened.is_empty());
    });
}

#[test]
fn picker_routes_to_tags_or_playlists() {
    on_the_ui_thread(|| {
        setup("picker");
        platform().lock().unwrap().lists = vec![(
            PlaylistFile { id: "content://files/Yol.m3u8".into(), name: "Yol.m3u8".into(), own: true },
            b"#EXTM3U\n".to_vec(),
        )];
        tini::playlists::set(tini::playlists::load(&tini::library::library()));

        // (a track's cover: kept for the editor, no list touched)
        tags::open(&[1]).expect("opened");
        assert_eq!(tags::picked_cover(), None);
        tags::choose_cover();
        picker::picked(Picked::Jpeg(jpeg()));
        assert_eq!(tags::picked_cover(), Some(jpeg()));
        assert!(platform().lock().unwrap().pictures.is_empty());

        // (a list's picture: saved as the list's, the editor's cover as it was)
        tini::playlists::choose_cover("content://files/Yol.m3u8");
        picker::picked(Picked::Jpeg(b"list".to_vec()));
        let p = platform().lock().unwrap();
        assert_eq!(p.pictures, vec![("Pictures/Tını/Listeler/Yol.jpg".to_string(), b"list".to_vec())]);
        assert_eq!(p.picks, 2);
        drop(p);
        assert_eq!(tags::picked_cover(), Some(jpeg()));

        // (an answer nobody asked for is dropped; a fresh editor starts without a picked cover)
        picker::picked(Picked::Jpeg(b"late".to_vec()));
        assert_eq!(tags::picked_cover(), Some(jpeg()));
        tags::open(&[1]).expect("opened");
        assert_eq!(tags::picked_cover(), None);
    });
}

/// Waits (up to 5 s) for `done`.
fn eventually(done: impl Fn() -> bool) -> bool {
    for _ in 0..500 {
        if done() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    false
}

#[test]
fn covers_forgotten_again_after_the_reload() {
    on_the_ui_thread(|| {
        setup("covers-reload");
        let dir = cache().join("covers");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("11-300.jpg"), b"other album's art").unwrap();
        assert!(tini::library::cover_path(11, &uri(3), 300).is_some());
        tags::save(&[1], Edit { album: Some(Some("Yeni".into())), cover: Some(Some(jpeg())), ..Edit::default() });
        tags::wait_saved();
        // (redrawn before the system's scan: the old art is cached again)
        assert!(tini::library::cover_path(10, &uri(1), 300).is_none());
        assert!(eventually(|| dir.join("10-300.jpg").exists()));
        assert!(tini::library::cover_path(10, &uri(1), 300).is_some());
        let asked = platform().lock().unwrap().covers_asked.iter().filter(|&&a| a == 10).count();

        // (a reload before the scan reached the file: its row as it was; forgotten all the same)
        tini::library::install_library(Library::new(vec![local(1, 10, "tone.flac"), local(2, 10, "tone-v24.mp3")]));
        assert!(!dir.join("10-300.jpg").exists());
        assert!(dir.join("11-300.jpg").exists());
        assert!(tini::library::cover_path(10, &uri(1), 300).is_none());
        assert!(eventually(|| platform().lock().unwrap().covers_asked.iter().filter(|&&a| a == 10).count() > asked));
        assert!(eventually(|| dir.join("10-300.jpg").exists()));
        assert!(tini::library::cover_path(10, &uri(1), 300).is_some());
        let asked = platform().lock().unwrap().covers_asked.iter().filter(|&&a| a == 10).count();

        // (the scan's reload: track 1 now in album 11, which had a cover cached)
        tini::library::install_library(Library::new(vec![local(1, 11, "tone.flac"), local(2, 10, "tone-v24.mp3")]));
        assert!(!dir.join("10-300.jpg").exists());
        assert!(!dir.join("11-300.jpg").exists());
        assert!(tini::library::cover_path(10, &uri(2), 300).is_none());
        assert!(eventually(|| platform().lock().unwrap().covers_asked.iter().filter(|&&a| a == 10).count() > asked));
        assert!(tini::library::cover_path(11, &uri(1), 300).is_none());
        assert!(eventually(|| platform().lock().unwrap().covers_asked.contains(&11)));

        // (a minute after the save, a reload forgets nothing)
        assert!(eventually(|| dir.join("11-300.jpg").exists()));
        assert!(eventually(|| dir.join("10-300.jpg").exists()));
        tags::advance_clock(std::time::Duration::from_secs(61));
        tini::library::install_library(Library::new(vec![local(1, 11, "tone.flac"), local(2, 10, "tone-v24.mp3")]));
        assert!(dir.join("11-300.jpg").exists());
        assert!(dir.join("10-300.jpg").exists());
    });
}

#[test]
fn a_save_while_one_is_written_is_refused() {
    on_the_ui_thread(|| {
        let paths = setup("busy");
        HOLD.store(true, std::sync::atomic::Ordering::SeqCst);
        tags::save(&[1], pop());
        let told = tini::ui::shell::messages_told();
        tags::save(&[3], pop());
        assert_eq!(tini::ui::shell::messages_told(), told + 1);
        assert_eq!(waiting_message(), Some(Message::Tags(TagsMessage::Failed)));
        // (nor can the editor read a file being written: told)
        assert!(tags::open(&[1]).is_none());
        assert_eq!(tini::ui::shell::messages_told(), told + 2);
        HOLD.store(false, std::sync::atomic::Ordering::SeqCst);
        tags::wait_saved();
        assert_eq!(genre(&paths[0]).as_deref(), Some("Pop"));
        assert_ne!(genre(&paths[2]).as_deref(), Some("Pop"));
        assert_eq!(platform().lock().unwrap().consents, vec![vec![uri(1)]]);
        // (and once written, the next one goes)
        tags::save(&[3], pop());
        tags::wait_saved();
        assert_eq!(genre(&paths[2]).as_deref(), Some("Pop"));
    });
}

#[test]
fn a_panic_midway_is_told_and_the_written_rescanned() {
    on_the_ui_thread(|| {
        let paths = setup("panic");
        platform().lock().unwrap().panic_on = Some(uri(2));
        let told = tini::ui::shell::messages_told();
        tags::save(&[1, 2, 3], pop());
        tags::wait_saved();
        assert_eq!(genre(&paths[0]).as_deref(), Some("Pop"));
        assert_ne!(genre(&paths[2]).as_deref(), Some("Pop"));
        assert_eq!(platform().lock().unwrap().rescans, vec![vec![uri(1)]]);
        assert_eq!(tini::ui::shell::messages_told(), told + 1);
        assert_eq!(waiting_message(), Some(Message::Tags(TagsMessage::Failed)));
        // (not left busy)
        platform().lock().unwrap().panic_on = None;
        tags::save(&[3], pop());
        tags::wait_saved();
        assert_eq!(genre(&paths[2]).as_deref(), Some("Pop"));
    });
}

#[test]
fn descriptors_read_and_written() {
    on_the_ui_thread(|| {
        let paths = setup("fds");
        platform().lock().unwrap().use_fds = true;
        let opened = tags::open(&[1, 2]).expect("opened");
        assert_eq!(opened.fields[0].genre.as_deref(), Some("Türk Sanat Müziği"));
        tags::save(&[1, 2], pop());
        tags::wait_saved();
        assert_eq!(genre(&paths[0]).as_deref(), Some("Pop"));
        assert_eq!(genre(&paths[1]).as_deref(), Some("Pop"));
        // (a descriptor that isn't one: not opened, no panic)
        platform().lock().unwrap().bad_fd = true;
        assert!(tags::open(&[1]).is_none());
    });
}

#[test]
fn a_fresh_editor_ignores_an_earlier_pick() {
    on_the_ui_thread(|| {
        setup("stale-pick");
        tags::open(&[1]).expect("opened");
        tags::choose_cover();
        // (the editor closed, another opened before the picker answered)
        tags::open(&[3]).expect("opened");
        picker::picked(Picked::Jpeg(jpeg()));
        assert_eq!(tags::picked_cover(), None);
    });
}

#[test]
fn consent_never_answered_does_not_block_later_saves() {
    on_the_ui_thread(|| {
        let paths = setup("unanswered");
        platform().lock().unwrap().unanswered = true;
        tags::save(&[1], pop());
        assert_eq!(tags::pending_edit(), Some(pop()));
        // (a second save while the first still waits for its answer: refused, told once)
        let rock = Edit { genre: Some(Some("Rock".into())), ..Edit::default() };
        let told = tini::ui::shell::messages_told();
        tags::save(&[1], rock.clone());
        assert_eq!(tags::pending_edit(), Some(pop()));
        assert_eq!(tini::ui::shell::messages_told(), told + 1);
        // Never answered for over two minutes: a new save takes its place.
        tags::advance_clock(std::time::Duration::from_secs(150));
        tags::save(&[1], rock.clone());
        assert_eq!(tags::pending_edit(), Some(rock));
        assert_eq!(platform().lock().unwrap().consents.len(), 2);
        // Opening the editor lets a stale one go too.
        tags::advance_clock(std::time::Duration::from_secs(150));
        tags::open(&[1]).expect("opened");
        assert_eq!(tags::pending_edit(), None);
        // The dialog gone with its activity: let go silently, nothing written.
        tags::save(&[1], pop());
        assert!(tags::pending_edit().is_some());
        let told = tini::ui::shell::messages_told();
        tags::consent_lost();
        assert_eq!(tags::pending_edit(), None);
        assert_eq!(tini::ui::shell::messages_told(), told);
        tags::consented(true);
        tags::wait_saved();
        assert_ne!(genre(&paths[0]).as_deref(), Some("Pop"));
        assert!(platform().lock().unwrap().opened.iter().all(|(_, write)| !write));
    });
}

#[test]
fn covers_of_every_save_in_the_last_minute_forgotten() {
    on_the_ui_thread(|| {
        setup("covers-two-saves");
        let dir = cache().join("covers");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Album 10's cover saved, then album 20's, before any reload.
        tags::save(&[1, 2], Edit { cover: Some(Some(jpeg())), ..Edit::default() });
        tags::wait_saved();
        tags::save(&[3], pop());
        tags::wait_saved();
        // (both redrawn before the system's scans: the old art cached again)
        for f in ["10-300.jpg", "20-300.jpg", "30-300.jpg"] {
            std::fs::write(dir.join(f), b"old art").unwrap();
        }
        // The scans' reload, track 1 moved to album 30 meanwhile: the first save's albums, old and new, forgotten
        // too.
        tini::library::install_library(Library::new(vec![local(1, 30, "tone.flac"), local(2, 10, "tone-v24.mp3"), local(3, 20, "tone.m4a")]));
        assert!(!dir.join("10-300.jpg").exists());
        assert!(!dir.join("20-300.jpg").exists());
        assert!(!dir.join("30-300.jpg").exists());
    });
}

#[test]
fn consent_that_could_not_be_asked_is_a_failure() {
    on_the_ui_thread(|| {
        let paths = setup("consent-failed");
        platform().lock().unwrap().unanswered = true;
        let before = std::fs::read(&paths[0]).unwrap();
        tags::save(&[1], pop());
        assert!(tags::pending_edit().is_some());
        let told = tini::ui::shell::messages_told();
        tags::consent_failed();
        tags::wait_saved();
        assert_eq!(tags::pending_edit(), None);
        assert_eq!(tini::ui::shell::messages_told(), told + 1);
        assert_eq!(waiting_message(), Some(Message::Tags(TagsMessage::Failed)));
        assert_eq!(std::fs::read(&paths[0]).unwrap(), before);
        let p = platform().lock().unwrap();
        assert!(p.rescans.is_empty());
        assert!(p.opened.iter().all(|(_, write)| !write));
    });
}
