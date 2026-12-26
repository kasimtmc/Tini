//! The desktop's library: the user's folders scanned (sub-folders, each file once, symlink loops not followed),
//! remembered in an index (files read again only where they changed; a corrupt index rebuilt), the scan in the
//! background (a newer one cancelling the running one), and the covers (the embedded one, else the folder's picture).
//! Temporary folders, files copied from `tests/data`.
#![cfg(not(target_os = "android"))]

use kompoz::audio_tags::AudioTags;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use tini::platform::TrackFile;
use tini::platform::desktop::index::{Index, Tags};
use tini::platform::desktop::scan::{Scanner, read_tags, scan};
use tini::platform::desktop::bridge;
use tini::tags::{self, Edit};
use tini_library::Track;

/// A fresh folder of one test.
fn folder(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tini-scan-test-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name)
}

/// The sample `name` copied to `to` (its folders made).
fn put(name: &str, to: &Path) -> PathBuf {
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::copy(data(name), to).unwrap();
    to.to_path_buf()
}

fn edit(path: &Path, e: &Edit) {
    let mut t = AudioTags::read(path).unwrap();
    tags::apply(&mut t, e);
    t.save(path).unwrap();
}

fn title_of(name: &str) -> String {
    read_tags(&data(name)).unwrap().title.unwrap()
}

fn never() -> bool {
    false
}

fn titles(tracks: &[Track]) -> Vec<String> {
    let mut t: Vec<String> = tracks.iter().map(|t| t.title.clone()).collect();
    t.sort();
    t
}

/// A reader counting its reads.
fn counting(n: &AtomicUsize) -> impl Fn(&Path) -> Option<Tags> + '_ {
    move |p| {
        n.fetch_add(1, Ordering::SeqCst);
        read_tags(p)
    }
}

#[test]
fn scans_sub_folders_and_skips_others() {
    let dir = folder("sub-folders");
    put("tone.flac", &dir.join("a/x.flac"));
    put("tone-v24.mp3", &dir.join("a/b/y.mp3"));
    std::fs::write(dir.join("a/z.txt"), "not music").unwrap();
    let tracks = scan(&[dir.join("a")], &mut Index::default(), &read_tags, &never);
    assert_eq!(tracks.len(), 2);
    let mut want = vec![title_of("tone.flac"), title_of("tone-v24.mp3")];
    want.sort();
    assert_eq!(titles(&tracks), want);
    let flac = tracks.iter().find(|t| t.name == "x.flac").unwrap();
    assert_eq!(flac.artist.as_deref(), Some("Işıl Ğüneş"));
    assert_eq!(flac.album.as_deref(), Some("Çağ"));
    assert_eq!((flac.track, flac.disc, flac.year), (3, 1, 1987));
    assert!(flac.duration_ms > 0, "the sample's length from its tags");
    assert!(flac.playable());
}

#[test]
fn title_falls_back_to_the_file_name() {
    let dir = folder("title-fallback");
    let f = put("tone.flac", &dir.join("Bir Şarkı.FLAC"));
    edit(&f, &Edit { title: Some(None), ..Edit::default() });
    let tracks = scan(&[dir.clone()], &mut Index::default(), &read_tags, &never);
    assert_eq!(titles(&tracks), ["Bir Şarkı"]);
}

#[test]
fn overlapping_folders_give_each_file_once() {
    let dir = folder("overlap");
    put("tone.flac", &dir.join("a/x.flac"));
    put("tone-v24.mp3", &dir.join("a/b/y.mp3"));
    let both = [dir.join("a"), dir.join("a/b")];
    assert_eq!(scan(&both, &mut Index::default(), &read_tags, &never).len(), 2);
    let child_first = [dir.join("a/b"), dir.join("a")];
    assert_eq!(scan(&child_first, &mut Index::default(), &read_tags, &never).len(), 2);
    std::os::unix::fs::symlink(dir.join("a/b"), dir.join("a/link")).unwrap();
    assert_eq!(scan(&both, &mut Index::default(), &read_tags, &never).len(), 2);
    // (a loop: a/b/up -> a)
    std::os::unix::fs::symlink(dir.join("a"), dir.join("a/b/up")).unwrap();
    assert_eq!(scan(&both, &mut Index::default(), &read_tags, &never).len(), 2);
}

#[test]
fn unchanged_files_are_not_reread() {
    let dir = folder("unchanged");
    let x = put("tone.flac", &dir.join("x.flac"));
    let y = put("tone-v24.mp3", &dir.join("y.mp3"));
    put("tone.m4a", &dir.join("z.m4a"));
    let mut ix = Index::default();
    let n = AtomicUsize::new(0);
    assert_eq!(scan(&[dir.clone()], &mut ix, &counting(&n), &never).len(), 3);
    assert_eq!(n.swap(0, Ordering::SeqCst), 3);
    // (kept and loaded again: the same)
    let path = dir.join("library-index");
    ix.save(&path).unwrap();
    let mut ix = Index::load(&path);
    assert_eq!(ix.len(), 3);
    assert_eq!(scan(&[dir.clone()], &mut ix, &counting(&n), &never).len(), 3);
    assert_eq!(n.swap(0, Ordering::SeqCst), 0);
    let later = SystemTime::now() + Duration::from_secs(10);
    std::fs::File::options().write(true).open(&x).unwrap().set_modified(later).unwrap();
    assert_eq!(scan(&[dir.clone()], &mut ix, &counting(&n), &never).len(), 3);
    assert_eq!(n.swap(0, Ordering::SeqCst), 1);
    std::fs::remove_file(&y).unwrap();
    let tracks = scan(&[dir.clone()], &mut ix, &counting(&n), &never);
    assert_eq!(tracks.len(), 2);
    assert!(!tracks.iter().any(|t| t.name == "y.mp3"));
    assert_eq!(ix.len(), 2, "the vanished file dropped from the index");
}

#[test]
fn corrupt_index_is_rebuilt() {
    let dir = folder("corrupt");
    put("tone.flac", &dir.join("m/x.flac"));
    put("tone-v24.mp3", &dir.join("m/y.mp3"));
    let path = dir.join("library-index");
    std::fs::write(&path, b"\xff\xfe garbage \0\n\tmore").unwrap();
    let mut ix = Index::load(&path);
    assert!(ix.is_empty());
    let n = AtomicUsize::new(0);
    assert_eq!(scan(&[dir.join("m")], &mut ix, &counting(&n), &never).len(), 2);
    assert_eq!(n.load(Ordering::SeqCst), 2);
    // (cut short mid-line: empty too)
    ix.save(&path).unwrap();
    let text = std::fs::read(&path).unwrap();
    std::fs::write(&path, &text[..text.len() - 5]).unwrap();
    assert!(Index::load(&path).is_empty());
    assert!(Index::load(&dir.join("none")).is_empty());
}

/// A scanner over `dir/library-index` with `read`, telling its changes to a counter.
fn scanner(dir: &Path, read: impl Fn(&Path) -> Option<Tags> + Send + Sync + 'static) -> (Arc<Scanner>, Arc<AtomicUsize>) {
    let changes = Arc::new(AtomicUsize::new(0));
    let told = changes.clone();
    let s = Scanner::new(
        dir.join("library-index"),
        Box::new(read),
        Box::new(move || {
            told.fetch_add(1, Ordering::SeqCst);
        }),
    );
    (s, changes)
}

/// A reader taking `ms` for each file, counting its reads.
fn slow(ms: u64, reads: Arc<AtomicUsize>) -> impl Fn(&Path) -> Option<Tags> + Send + Sync + 'static {
    move |p| {
        reads.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(ms));
        read_tags(p)
    }
}

fn wait_for(what: impl Fn() -> bool) {
    let start = Instant::now();
    while !what() {
        assert!(start.elapsed() < Duration::from_secs(20), "timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn removed_folder_mid_scan_leaves_no_tracks() {
    let dir = folder("removed-mid-scan");
    for i in 0..4 {
        put("tone.flac", &dir.join(format!("a/{i}.flac")));
    }
    put("tone-v24.mp3", &dir.join("b/y.mp3"));
    // (the scan itself: cancelled after the first file, nothing of the folder)
    let n = AtomicUsize::new(0);
    let cancel = || n.load(Ordering::SeqCst) >= 1;
    let tracks = scan(&[dir.join("a")], &mut Index::default(), &counting(&n), &cancel);
    assert!(tracks.is_empty());
    // (the bridge's library: the folder removed while its scan runs)
    let reads = Arc::new(AtomicUsize::new(0));
    let (s, _) = scanner(&dir, slow(150, reads.clone()));
    let (a, b) = (dir.join("a"), dir.join("b"));
    s.query(&[a.clone(), b.clone()]);
    wait_for(|| reads.load(Ordering::SeqCst) >= 1);
    s.query(&[b.clone()]);
    s.settle();
    let tracks = s.query(&[b.clone()]);
    s.settle();
    assert_eq!(tracks.len(), 1, "{:?}", titles(&tracks));
    assert_eq!(tracks[0].name, "y.mp3");
    // (and none of them come back from the index on the next start)
    let (again, _) = scanner(&dir, read_tags);
    let tracks = again.query(&[b.clone()]);
    assert!(tracks.iter().all(|t| t.name == "y.mp3"), "{:?}", titles(&tracks));
    again.settle();
}

#[test]
fn query_returns_while_reader_is_slow() {
    let dir = folder("slow-reader");
    for i in 0..5 {
        put("tone.flac", &dir.join(format!("m/{i}.flac")));
    }
    let reads = Arc::new(AtomicUsize::new(0));
    let (s, changes) = scanner(&dir, slow(300, reads.clone()));
    let start = Instant::now();
    let first = s.query(&[dir.join("m")]);
    assert!(start.elapsed() < Duration::from_millis(200), "the scan runs in the background");
    assert!(first.is_empty());
    assert!(s.is_scanning());
    s.settle();
    assert_eq!(reads.load(Ordering::SeqCst), 5);
    assert!(changes.load(Ordering::SeqCst) >= 1, "the library told it changed");
    assert_eq!(s.query(&[dir.join("m")]).len(), 5);
    s.settle();
    // (the next start: the index's tracks at once, nothing read again)
    let reads = Arc::new(AtomicUsize::new(0));
    let (s, changes) = scanner(&dir, slow(300, reads.clone()));
    assert_eq!(s.query(&[dir.join("m")]).len(), 5);
    s.settle();
    assert_eq!(reads.load(Ordering::SeqCst), 0);
    assert_eq!(changes.load(Ordering::SeqCst), 0, "nothing changed: nothing told");
}

#[test]
fn rescan_rereads_those_files() {
    let dir = folder("rescan");
    let x = put("tone.flac", &dir.join("m/x.flac"));
    put("tone-v24.mp3", &dir.join("m/y.mp3"));
    let reads = Arc::new(AtomicUsize::new(0));
    let (s, _) = scanner(&dir, slow(0, reads.clone()));
    s.query(&[dir.join("m")]);
    s.settle();
    assert_eq!(reads.swap(0, Ordering::SeqCst), 2);
    s.rescan(&[x.clone()]);
    s.settle();
    assert_eq!(reads.load(Ordering::SeqCst), 1);
}

#[test]
fn ids_are_stable() {
    let dir = folder("ids");
    let x = put("tone.flac", &dir.join("one/x.flac"));
    let y = put("tone.flac", &dir.join("two/y.flac"));
    let first = scan(&[dir.clone()], &mut Index::default(), &read_tags, &never);
    let again = scan(&[dir.clone()], &mut Index::default(), &read_tags, &never);
    let by = |ts: &[Track], name: &str| ts.iter().find(|t| t.name == name).cloned().unwrap();
    assert_eq!(by(&first, "x.flac").id, by(&again, "x.flac").id);
    assert_eq!(by(&first, "x.flac").album_id, by(&again, "x.flac").album_id);
    assert!(by(&first, "x.flac").id >= 0);
    assert_ne!(by(&first, "x.flac").id, by(&first, "y.flac").id);
    // (one album, two folders: the same album)
    assert_eq!(by(&first, "x.flac").album_id, by(&first, "y.flac").album_id);
    edit(&x, &Edit { album_artist: Some(Some("Birinci".into())), ..Edit::default() });
    edit(&y, &Edit { album_artist: Some(Some("İkinci".into())), ..Edit::default() });
    let other = scan(&[dir.clone()], &mut Index::default(), &read_tags, &never);
    assert_ne!(by(&other, "x.flac").album_id, by(&other, "y.flac").album_id);
    // (no album: the folder's)
    edit(&x, &Edit { album: Some(None), ..Edit::default() });
    let z = put("tone.flac", &dir.join("one/z.flac"));
    edit(&z, &Edit { album: Some(None), artist: Some(Some("Başka".into())), ..Edit::default() });
    let none = scan(&[dir.clone()], &mut Index::default(), &read_tags, &never);
    assert_eq!(by(&none, "x.flac").album_id, by(&none, "z.flac").album_id);
    assert_ne!(by(&none, "x.flac").album_id, by(&none, "y.flac").album_id);
}

#[test]
fn a_track_is_its_canonical_path() {
    let dir = folder("identity");
    let f = put("tone.flac", &dir.join("Müzik ve #1/a b.flac"));
    let tracks = scan(&[dir.join("Müzik ve #1")], &mut Index::default(), &read_tags, &never);
    let t = &tracks[0];
    let canonical = f.canonicalize().unwrap();
    assert_eq!(t.path, canonical.to_str().unwrap().trim_start_matches('/'));
    assert!(!t.path.starts_with('/'));
    assert!(t.uri.starts_with("file:///"), "{}", t.uri);
    assert!(t.uri.ends_with("/M%C3%BCzik%20ve%20%231/a%20b.flac"), "{}", t.uri);
    assert_eq!(t.name, "a b.flac");
    assert_eq!(t.size, std::fs::metadata(&f).unwrap().len());
    let mtime = std::fs::metadata(&f).unwrap().modified().unwrap();
    assert_eq!(t.date_added, mtime.duration_since(SystemTime::UNIX_EPOCH).unwrap().as_millis() as i64);
    assert_eq!(bridge().open_track(&t.uri, false), Some(TrackFile::Path(canonical.clone())));
    assert_eq!(bridge().open_track(&t.uri, true), Some(TrackFile::Path(canonical)));
    assert_eq!(bridge().open_track("file:///no/such/file.flac", false), None);
}

#[test]
fn cover_from_tags_then_folder() {
    let dir = folder("covers");
    let with_art = put("tone.flac", &dir.join("one/x.flac"));
    let bare = put("tone.flac", &dir.join("two/y.flac"));
    edit(&bare, &Edit { cover: Some(None), ..Edit::default() });
    let lone = put("tone.flac", &dir.join("three/z.flac"));
    edit(&lone, &Edit { cover: Some(None), ..Edit::default() });
    let picture = b"\xff\xd8\xff\xe0 the folder's picture \xff\xd9".to_vec();
    std::fs::write(dir.join("two/Cover.JPG"), &picture).unwrap();
    std::fs::write(dir.join("three/notes.jpg"), b"not a cover").unwrap();
    let tracks = scan(&[dir.clone()], &mut Index::default(), &read_tags, &never);
    let uri = |name: &str| tracks.iter().find(|t| t.name == name).unwrap().uri.clone();
    let out = dir.join("out.jpg");
    let embedded = tags::read_fields(&AudioTags::read(&with_art).unwrap()).1.unwrap();
    assert!(bridge().cover(0, &uri("x.flac"), 300, &out));
    assert_eq!(std::fs::read(&out).unwrap(), embedded);
    assert!(bridge().cover(0, &uri("y.flac"), 300, &out));
    assert_eq!(std::fs::read(&out).unwrap(), picture);
    let _ = std::fs::remove_file(&out);
    assert!(!bridge().cover(0, &uri("z.flac"), 300, &out));
    assert!(!out.exists());
}

#[test]
fn missing_folder_contributes_nothing() {
    let dir = folder("missing");
    put("tone.flac", &dir.join("here/x.flac"));
    let tracks = scan(&[dir.join("gone"), dir.join("here")], &mut Index::default(), &read_tags, &never);
    assert_eq!(tracks.len(), 1);
    assert!(scan(&[dir.join("gone")], &mut Index::default(), &read_tags, &never).is_empty());
}

#[test]
fn the_desktop_downloads_into_music_tini() {
    // (the XDG Music folder of a test's own home: never the user's)
    let dir = folder("music-dir");
    let config = dir.join("config");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("user-dirs.dirs"), format!("XDG_MUSIC_DIR=\"{}/Muzik\"\n", dir.display())).unwrap();
    let _env = ENV.lock().unwrap();
    // SAFETY: the one test of this process that changes the environment, under its lock.
    unsafe { std::env::set_var("XDG_CONFIG_HOME", &config) };
    let music = bridge().music_dir();
    unsafe { std::env::remove_var("XDG_CONFIG_HOME") };
    assert_eq!(music, Some(dir.join("Muzik/Tını")));
    assert!(dir.join("Muzik/Tını").is_dir());
}

static ENV: Mutex<()> = Mutex::new(());
