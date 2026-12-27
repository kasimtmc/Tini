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
use kompoz::graphics::{decode_to_image_bitmap, encode_jpeg, encode_png};
use tini::platform::desktop::index::{Entry, Index, Tags};
use tini::platform::desktop::scan::{Scanner, read_tags, scan, track_of};
use tini::platform::desktop::bridge;
use tini::platform::desktop::watch::Watcher;
use tini::tags::{self, Edit};
use tini_library::Track;

/// A fresh folder of one test (its real path), removed when the test is done with it.
fn folder(test: &str) -> Scratch {
    let dir = std::env::temp_dir().join(format!("tini-scan-test-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Scratch(dir.canonicalize().unwrap())
}

/// A test's folder, removed when dropped (passed or not).
struct Scratch(PathBuf);

impl std::ops::Deref for Scratch {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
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
    // (the bridge's library: the folder removed while its scan runs; what it shows told after each file, each time
    // the most of the removed folder's tracks it holds noted)
    let reads = Arc::new(AtomicUsize::new(0));
    let me: Arc<Mutex<Option<std::sync::Weak<Scanner>>>> = Arc::new(Mutex::new(None));
    let most_of_a = Arc::new(AtomicUsize::new(0));
    let (a, b) = (dir.join("a"), dir.join("b"));
    let s = {
        let (me, most_of_a, a) = (me.clone(), most_of_a.clone(), a.clone());
        Scanner::new(
            dir.join("library-index"),
            Box::new(slow(150, reads.clone())),
            Box::new(move || {
                let Some(s) = me.lock().unwrap().as_ref().and_then(|w| w.upgrade()) else { return };
                let of_a = s.known().iter().filter(|t| Path::new(&format!("/{}", t.path)).starts_with(&a)).count();
                most_of_a.fetch_max(of_a, Ordering::SeqCst);
            }),
        )
    };
    *me.lock().unwrap() = Some(Arc::downgrade(&s));
    s.set_progress_every(Duration::ZERO);
    s.query(&[a.clone(), b.clone()]);
    wait_for(|| reads.load(Ordering::SeqCst) >= 1);
    s.query(&[b.clone()]);
    s.settle();
    // (the cancelled scan stopped at its first file: its folder's other files never read nor shown)
    assert!(reads.load(Ordering::SeqCst) <= 3, "reads: {}", reads.load(Ordering::SeqCst));
    assert!(most_of_a.load(Ordering::SeqCst) <= 1, "shown of a: {}", most_of_a.load(Ordering::SeqCst));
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
fn ids_are_pinned() {
    // (the same on every run and machine: a fixed path and album give these exact values)
    let tags = Tags {
        album: Some("Çağ".into()),
        album_artist: Some("Öykü".into()),
        artist: Some("Işıl".into()),
        ..Tags::default()
    };
    let e = Entry { root: "/home/kasim/Müzik".into(), size: 1, mtime_ns: 0, tags };
    let t = track_of("/home/kasim/Müzik/Çağ/03 Şarkı.flac", &e);
    assert_eq!(t.id, 8070846715567726777);
    assert_eq!(t.album_id, 2438247245314893370);
    let e = Entry { tags: Tags { album: None, ..e.tags.clone() }, ..e };
    assert_eq!(track_of("/home/kasim/Müzik/Çağ/03 Şarkı.flac", &e).album_id, 6774597513896445737);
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

/// A `w` x `h` picture of one colour.
fn picture(w: i32, h: i32, rgb: [u8; 3], png: bool) -> Vec<u8> {
    let rgba: Vec<u8> = (0..w * h).flat_map(|_| [rgb[0], rgb[1], rgb[2], 255]).collect();
    if png { encode_png(w, h, &rgba).unwrap() } else { encode_jpeg(w, h, &rgba, 95).unwrap() }
}

/// The cached cover: a JPEG, its size and its middle pixel's colour.
fn cached(out: &Path) -> (i32, i32, [u8; 3]) {
    let bytes = std::fs::read(out).unwrap();
    assert_eq!(&bytes[..2], b"\xff\xd8", "a JPEG");
    let b = decode_to_image_bitmap(&bytes).unwrap();
    let (w, h) = (b.width(), b.height());
    let px = b.pixels();
    let i = (((h / 2) * w + w / 2) * 4) as usize;
    (w, h, [px[i], px[i + 1], px[i + 2]])
}

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) < 24)
}

#[test]
fn cover_from_tags_then_folder() {
    let dir = folder("covers");
    let (red, blue, green) = ([220, 20, 20], [20, 20, 220], [20, 200, 20]);
    let with_art = put("tone.flac", &dir.join("one/x.flac"));
    edit(&with_art, &Edit { cover: Some(Some(picture(1200, 900, red, false))), ..Edit::default() });
    let bare = put("tone.flac", &dir.join("two/y.flac"));
    edit(&bare, &Edit { cover: Some(None), ..Edit::default() });
    let lone = put("tone.flac", &dir.join("three/z.flac"));
    edit(&lone, &Edit { cover: Some(None), ..Edit::default() });
    let small = put("tone.flac", &dir.join("four/w.flac"));
    edit(&small, &Edit { cover: Some(None), ..Edit::default() });
    // (a big PNG named `Cover.JPG`: what it is decides; `cover` before `folder`)
    std::fs::write(dir.join("two/Cover.JPG"), picture(800, 1600, blue, true)).unwrap();
    std::fs::write(dir.join("two/folder.png"), picture(800, 800, green, true)).unwrap();
    std::fs::write(dir.join("three/notes.jpg"), b"not a cover").unwrap();
    std::fs::write(dir.join("four/front.jpeg"), picture(100, 80, green, false)).unwrap();
    let tracks = scan(&[dir.clone()], &mut Index::default(), &read_tags, &never);
    let uri = |name: &str| tracks.iter().find(|t| t.name == name).unwrap().uri.clone();
    let out = dir.join("out.jpg");
    assert!(bridge().cover(0, &uri("x.flac"), 300, &out));
    let (w, h, c) = cached(&out);
    assert_eq!((w, h), (300, 225));
    assert!(near(c, red), "{c:?}");
    assert!(bridge().cover(0, &uri("y.flac"), 300, &out));
    let (w, h, c) = cached(&out);
    assert_eq!((w, h), (150, 300));
    assert!(near(c, blue), "{c:?}");
    // (a smaller picture isn't made bigger)
    assert!(bridge().cover(0, &uri("w.flac"), 300, &out));
    let (w, h, c) = cached(&out);
    assert_eq!((w, h), (100, 80));
    assert!(near(c, green), "{c:?}");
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
fn hidden_folders_under_an_added_one_are_skipped() {
    let dir = folder("hidden");
    put("tone.flac", &dir.join("a/x.flac"));
    // (a disk's trash, a program's cache, a hidden file beside the songs)
    put("tone.flac", &dir.join("a/.Trash-1000/files/deleted.flac"));
    put("tone-v24.mp3", &dir.join("a/b/.cache/game.mp3"));
    put("tone.flac", &dir.join("a/._x.flac"));
    let tracks = scan(&[dir.join("a")], &mut Index::default(), &read_tags, &never);
    assert_eq!(tracks.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["x.flac"]);
    // (a hidden folder the user added itself still counts; only what is hidden under it doesn't)
    put("tone.flac", &dir.join(".music/y.flac"));
    put("tone.flac", &dir.join(".music/.old/z.flac"));
    let tracks = scan(&[dir.join(".music")], &mut Index::default(), &read_tags, &never);
    assert_eq!(tracks.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["y.flac"]);
}

#[test]
fn a_folder_out_of_reach_keeps_its_index() {
    let dir = folder("out-of-reach");
    put("tone.flac", &dir.join("disk/x.flac"));
    put("tone-v24.mp3", &dir.join("disk/y.mp3"));
    put("tone.flac", &dir.join("here/z.flac"));
    let folders = [dir.join("disk"), dir.join("here")];
    let mut ix = Index::default();
    let n = AtomicUsize::new(0);
    assert_eq!(scan(&folders, &mut ix, &counting(&n), &never).len(), 3);
    // (the disk unplugged: its songs not shown, but what was read of them kept)
    std::fs::rename(dir.join("disk"), dir.join("away")).unwrap();
    let tracks = scan(&folders, &mut ix, &counting(&n), &never);
    assert_eq!(titles(&tracks).len(), 1);
    assert_eq!(ix.len(), 3);
    // (plugged in again: back, nothing read again)
    std::fs::rename(dir.join("away"), dir.join("disk")).unwrap();
    n.store(0, Ordering::SeqCst);
    assert_eq!(scan(&folders, &mut ix, &counting(&n), &never).len(), 3);
    assert_eq!(n.load(Ordering::SeqCst), 0);
    // (a folder taken out of the list: its entries go, reachable or not)
    std::fs::rename(dir.join("disk"), dir.join("away")).unwrap();
    scan(&[dir.join("here")], &mut ix, &counting(&n), &never);
    assert_eq!(ix.len(), 1);
}

#[test]
fn a_folder_out_of_reach_shows_nothing_until_it_returns() {
    let dir = folder("out-of-reach-scanner");
    put("tone.flac", &dir.join("disk/x.flac"));
    put("tone-v24.mp3", &dir.join("disk/y.mp3"));
    let disk = [dir.join("disk")];
    let reads = Arc::new(AtomicUsize::new(0));
    let (s, _) = scanner(&dir, slow(0, reads.clone()));
    s.query(&disk);
    s.settle();
    assert_eq!(s.query(&disk).len(), 2);
    std::fs::rename(dir.join("disk"), dir.join("away")).unwrap();
    s.rescan(&[]);
    s.settle();
    assert!(s.query(&disk).is_empty());
    assert_eq!(Index::load(&dir.join("library-index")).len(), 2, "kept on the disk too");
    // (the next start: not shown from the index either)
    let (again, _) = scanner(&dir, slow(0, reads.clone()));
    assert!(again.query(&disk).is_empty());
    again.settle();
    std::fs::rename(dir.join("away"), dir.join("disk")).unwrap();
    reads.store(0, Ordering::SeqCst);
    again.rescan(&[]);
    again.settle();
    assert_eq!(again.query(&disk).len(), 2);
    assert_eq!(reads.load(Ordering::SeqCst), 0, "unchanged files not read again");
}

#[test]
fn a_changed_scan_is_walked_once() {
    // (a change told makes the app ask again, as the bridge's library does: no second walk for that)
    let dir = folder("walked-once");
    put("tone.flac", &dir.join("m/x.flac"));
    let me: Arc<Mutex<Option<std::sync::Weak<Scanner>>>> = Arc::new(Mutex::new(None));
    let asked = Arc::new(Mutex::new(vec![dir.join("m")]));
    let s = {
        let (me, asked) = (me.clone(), asked.clone());
        Scanner::new(
            dir.join("library-index"),
            Box::new(read_tags),
            Box::new(move || {
                if let Some(s) = me.lock().unwrap().as_ref().and_then(|w| w.upgrade()) {
                    let folders = asked.lock().unwrap().clone();
                    s.query(&folders);
                }
            }),
        )
    };
    *me.lock().unwrap() = Some(Arc::downgrade(&s));
    s.query(&[dir.join("m")]);
    s.settle();
    assert_eq!(s.scans(), 1);
    // (other folders asked: scanned; asked again: not)
    put("tone.flac", &dir.join("n/y.flac"));
    let both = [dir.join("m"), dir.join("n")];
    *asked.lock().unwrap() = both.to_vec();
    s.query(&both);
    s.settle();
    s.query(&both);
    s.settle();
    assert_eq!(s.scans(), 2);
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
    let before = std::env::var_os("XDG_CONFIG_HOME");
    unsafe { std::env::set_var("XDG_CONFIG_HOME", &config) };
    let music = bridge().music_dir();
    match before {
        Some(v) => unsafe { std::env::set_var("XDG_CONFIG_HOME", v) },
        None => unsafe { std::env::remove_var("XDG_CONFIG_HOME") },
    }
    assert_eq!(music, Some(dir.join("Muzik/Tını")));
    assert!(dir.join("Muzik/Tını").is_dir());
}

static ENV: Mutex<()> = Mutex::new(());

// ---- the folders watched ----

/// A watcher of `folders` counting its changes.
fn watcher(folders: &[PathBuf]) -> (Watcher, Arc<AtomicUsize>) {
    watcher_skipping(folders, &[])
}

/// A watcher of `folders` but `skip` (Tını's own folders) counting its changes.
fn watcher_skipping(folders: &[PathBuf], skip: &[PathBuf]) -> (Watcher, Arc<AtomicUsize>) {
    let changes = Arc::new(AtomicUsize::new(0));
    let told = changes.clone();
    let w = Watcher::new(
        folders,
        skip,
        Box::new(move || {
            told.fetch_add(1, Ordering::SeqCst);
        }),
    );
    w.wait_watching();
    (w, changes)
}

#[test]
fn adding_a_file_triggers_one_change() {
    let dir = folder("watch-add");
    std::fs::create_dir_all(dir.join("w")).unwrap();
    let (w, changes) = watcher(&[dir.join("w")]);
    put("tone.flac", &dir.join("w/x.flac"));
    put("tone-v24.mp3", &dir.join("w/y.mp3"));
    std::thread::sleep(Duration::from_millis(2000));
    assert_eq!(changes.load(Ordering::SeqCst), 1);
    // (a removal too; nothing once stopped)
    std::fs::remove_file(dir.join("w/x.flac")).unwrap();
    wait_for(|| changes.load(Ordering::SeqCst) == 2);
    drop(w);
    put("tone.flac", &dir.join("w/z.flac"));
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(changes.load(Ordering::SeqCst), 2);
}

#[test]
fn new_sub_folder_is_watched() {
    let dir = folder("watch-sub");
    std::fs::create_dir_all(dir.join("a")).unwrap();
    let (_w, changes) = watcher(&[dir.join("a")]);
    std::fs::create_dir_all(dir.join("a/new")).unwrap();
    wait_for(|| changes.load(Ordering::SeqCst) >= 1);
    std::thread::sleep(Duration::from_millis(700));
    changes.store(0, Ordering::SeqCst);
    put("tone.flac", &dir.join("a/new/x.flac"));
    wait_for(|| changes.load(Ordering::SeqCst) >= 1);
    // (and one made with its own sub-folder at once: the inner one watched as well)
    std::thread::sleep(Duration::from_millis(700));
    changes.store(0, Ordering::SeqCst);
    std::fs::create_dir_all(dir.join("a/two/deep")).unwrap();
    wait_for(|| changes.load(Ordering::SeqCst) >= 1);
    std::thread::sleep(Duration::from_millis(700));
    changes.store(0, Ordering::SeqCst);
    put("tone.flac", &dir.join("a/two/deep/y.flac"));
    wait_for(|| changes.load(Ordering::SeqCst) >= 1);
}

#[test]
fn own_tag_save_rereads_once() {
    let dir = folder("watch-own-save");
    let x = put("tone.flac", &dir.join("m/x.flac"));
    put("tone-v24.mp3", &dir.join("m/y.mp3"));
    let reads = Arc::new(AtomicUsize::new(0));
    let (s, _) = scanner(&dir, slow(0, reads.clone()));
    s.query(&[dir.join("m")]);
    s.settle();
    assert_eq!(reads.swap(0, Ordering::SeqCst), 2);
    // (the watcher asks the library for a scan, as the bridge's does)
    let fired = Arc::new(AtomicUsize::new(0));
    let w = {
        let (s, fired) = (s.clone(), fired.clone());
        Watcher::new(
            &[dir.join("m")],
            &[],
            Box::new(move || {
                s.rescan(&[]);
                fired.fetch_add(1, Ordering::SeqCst);
            }),
        )
    };
    w.wait_watching();
    // (a save as the tags' is: the file written, then rescanned through the bridge)
    edit(&x, &Edit { title: Some(Some("Yeni".into())), ..Edit::default() });
    s.rescan(&[x.clone()]);
    wait_for(|| fired.load(Ordering::SeqCst) >= 1);
    s.settle();
    drop(w);
    assert!(s.known().iter().any(|t| t.title == "Yeni"), "{:?}", titles(&s.known()));
    assert_eq!(reads.swap(0, Ordering::SeqCst), 1, "the saved file read once");
    s.query(&[dir.join("m")]);
    s.settle();
    assert_eq!(reads.load(Ordering::SeqCst), 0, "a second scan reads nothing");
}

#[test]
fn watching_starts_off_the_callers_path() {
    let dir = folder("watch-off-path");
    for i in 0..3000 {
        std::fs::create_dir_all(dir.join(format!("t/{}/{i}", i % 30))).unwrap();
    }
    let start = Instant::now();
    let w = Watcher::new(&[dir.join("t")], &[], Box::new(|| {}));
    let returned = start.elapsed();
    assert!(!w.is_watching(), "the folders are walked on the watcher's thread");
    w.wait_watching();
    assert!(w.is_watching());
    assert!(returned < start.elapsed());
}

#[test]
fn folders_made_while_events_were_lost_are_watched() {
    let dir = folder("watch-overflow");
    std::fs::create_dir_all(dir.join("a")).unwrap();
    let (w, changes) = watcher(&[dir.join("a")]);
    // (the queue overflows: what happened meanwhile never read, a sub-folder among it)
    w.lose_events(|| std::fs::create_dir_all(dir.join("a/lost/deep")).unwrap());
    wait_for(|| changes.load(Ordering::SeqCst) >= 1);
    std::thread::sleep(Duration::from_millis(700));
    changes.store(0, Ordering::SeqCst);
    put("tone.flac", &dir.join("a/lost/deep/x.flac"));
    wait_for(|| changes.load(Ordering::SeqCst) >= 1);
}

#[test]
fn hidden_folders_and_other_files_are_not_watched() {
    let dir = folder("watch-hidden");
    std::fs::create_dir_all(dir.join("w/.Trash-1000/files")).unwrap();
    let (_w, changes) = watcher(&[dir.join("w")]);
    put("tone.flac", &dir.join("w/.Trash-1000/files/x.flac"));
    std::fs::create_dir_all(dir.join("w/.cache/deep")).unwrap();
    put("tone-v24.mp3", &dir.join("w/.cache/deep/y.mp3"));
    // (a playlist saved, a download's hidden part file)
    std::fs::write(dir.join("w/Yol.m3u8"), "#EXTM3U\n").unwrap();
    std::fs::write(dir.join("w/.z.flac.part"), "part").unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(changes.load(Ordering::SeqCst), 0);
    put("tone.flac", &dir.join("w/z.flac"));
    wait_for(|| changes.load(Ordering::SeqCst) == 1);
    // (a hidden folder added itself is watched)
    std::fs::create_dir_all(dir.join(".music")).unwrap();
    let (_h, changes) = watcher(&[dir.join(".music")]);
    put("tone.flac", &dir.join(".music/x.flac"));
    wait_for(|| changes.load(Ordering::SeqCst) == 1);
}

#[test]
fn tinis_own_folders_are_not_watched() {
    let dir = folder("watch-own-folders");
    std::fs::create_dir_all(dir.join("w/data/tini")).unwrap();
    std::fs::create_dir_all(dir.join("w/cache/tini/covers")).unwrap();
    let (_w, changes) = watcher_skipping(&[dir.join("w")], &[dir.join("w/data/tini"), dir.join("w/cache/tini")]);
    put("tone.flac", &dir.join("w/data/tini/x.flac"));
    std::fs::write(dir.join("w/data/tini/library-index"), "x").unwrap();
    std::fs::create_dir_all(dir.join("w/cache/tini/covers/new")).unwrap();
    put("tone.flac", &dir.join("w/cache/tini/covers/new/y.flac"));
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(changes.load(Ordering::SeqCst), 0);
    put("tone.flac", &dir.join("w/z.flac"));
    wait_for(|| changes.load(Ordering::SeqCst) == 1);
}

#[test]
fn a_folder_that_comes_back_is_watched() {
    let dir = folder("watch-comes-back");
    let disk = dir.join("disk");
    let (w, changes) = watcher(&[disk.clone()]);
    // (plugged in: seen at the next look, every 30 s; a test's look now)
    put("tone.flac", &disk.join("x.flac"));
    w.recheck();
    wait_for(|| changes.load(Ordering::SeqCst) >= 1);
    std::thread::sleep(Duration::from_millis(700));
    changes.store(0, Ordering::SeqCst);
    put("tone.flac", &disk.join("sub/y.flac"));
    wait_for(|| changes.load(Ordering::SeqCst) >= 1);
    // (gone, then back)
    std::thread::sleep(Duration::from_millis(700));
    std::fs::remove_dir_all(&disk).unwrap();
    wait_for(|| changes.load(Ordering::SeqCst) >= 2);
    std::thread::sleep(Duration::from_millis(700));
    changes.store(0, Ordering::SeqCst);
    put("tone.flac", &disk.join("z.flac"));
    w.recheck();
    wait_for(|| changes.load(Ordering::SeqCst) >= 1);
    std::thread::sleep(Duration::from_millis(700));
    changes.store(0, Ordering::SeqCst);
    put("tone.flac", &disk.join("w.flac"));
    wait_for(|| changes.load(Ordering::SeqCst) >= 1);
}

#[test]
fn a_watch_dropped_mid_walk_stops_at_once() {
    let dir = folder("watch-drop-mid-walk");
    for i in 0..20000 {
        std::fs::create_dir_all(dir.join(format!("t/{}/{i}", i % 100))).unwrap();
    }
    let t = [dir.join("t")];
    let start = Instant::now();
    let w = Watcher::new(&t, &[], Box::new(|| {}));
    w.wait_watching();
    let whole = start.elapsed();
    drop(w);
    let w = Watcher::new(&t, &[], Box::new(|| {}));
    std::thread::sleep(whole / 10);
    let start = Instant::now();
    drop(w);
    assert!(start.elapsed() < whole / 2, "dropped in {:?}, a walk takes {whole:?}", start.elapsed());
}

#[test]
fn a_renamed_folder_inside_a_watched_one_stays_watched() {
    let dir = folder("watch-renamed-sub");
    std::fs::create_dir_all(dir.join("w/a/deep")).unwrap();
    let (_w, changes) = watcher(&[dir.join("w")]);
    std::fs::rename(dir.join("w/a"), dir.join("w/b")).unwrap();
    wait_for(|| changes.load(Ordering::SeqCst) >= 1);
    std::thread::sleep(Duration::from_millis(700));
    changes.store(0, Ordering::SeqCst);
    put("tone.flac", &dir.join("w/b/x.flac"));
    wait_for(|| changes.load(Ordering::SeqCst) >= 1);
    std::thread::sleep(Duration::from_millis(700));
    changes.store(0, Ordering::SeqCst);
    put("tone.flac", &dir.join("w/b/deep/y.flac"));
    wait_for(|| changes.load(Ordering::SeqCst) >= 1);
}
