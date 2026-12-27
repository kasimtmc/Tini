//! The app's library: read from the platform when the permission is there, read again (500 ms after the last of a
//! burst of changes) whenever the platform says it changed, shared as one `Arc<Library>`; and the albums' covers, a
//! disk cache filled by a worker (from the platform, or for another device's tracks from Konrul's `media.thumb`).
//!
//! The reading runs on KompozR's workers (`with_context_background`) from a coroutine of the UI thread, which takes
//! the result back there: the player, which lives on the UI thread, is told of every read library, and its saved
//! queue is restored once, after the first read.

use crate::platform::{self, Permission, bridge};
use kompoz::prelude::*;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, LazyLock, Mutex, OnceLock, RwLock};
use tini_library::{Album, Artist, Folder, Library};

/// How long a change waits for the next of a burst (a copy of an album announces each file).
const DEBOUNCE_MS: u64 = 500;

/// What the UI shows of the library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    /// False until the platform answered (Android's: not before the activity's `nativeInit`).
    pub checked: bool,
    pub permission: Permission,
    /// False until a library was read with the permission.
    pub loaded: bool,
    pub tracks: usize,
    /// One more on each read (the lists follow it).
    pub revision: u64,
}

impl Default for Status {
    fn default() -> Status {
        Status { checked: false, permission: Permission::None, loaded: false, tracks: 0, revision: 0 }
    }
}

static LIBRARY: LazyLock<RwLock<Arc<Library>>> = LazyLock::new(|| RwLock::new(Arc::new(Library::default())));

/// The current library, shared (not copied).
pub fn library() -> Arc<Library> {
    LIBRARY.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The library's lists, sorted once per read (on the worker that read it, not on the UI thread).
#[derive(Debug, Default)]
pub struct Views {
    pub artists: Vec<Artist>,
    pub albums: Vec<Album>,
    /// Every track, by title.
    pub tracks: Vec<i64>,
    pub folders: Vec<Folder>,
}

impl Views {
    pub fn new(lib: &Library) -> Views {
        Views { artists: lib.artists(), albums: lib.albums(), tracks: lib.tracks_sorted(), folders: lib.folders() }
    }
}

static VIEWS: LazyLock<RwLock<Arc<Views>>> = LazyLock::new(|| RwLock::new(Arc::new(Views::default())));

/// The current library's lists, shared (they change with [`Status::revision`]).
pub fn views() -> Arc<Views> {
    VIEWS.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// What the lists and pages show: a library and its lists, the phone's or another device's (`device`, by its
/// Konrul id; its tracks are remote ones).
#[derive(Clone)]
pub struct Catalog {
    pub lib: Arc<Library>,
    pub views: Arc<Views>,
    pub device: Option<String>,
}

/// The phone's own library as a catalog. Read in a composition, that composition runs again on each read.
pub fn local_catalog() -> Catalog {
    let _ = status().revision;
    Catalog { lib: library(), views: views(), device: None }
}

fn status_state() -> &'static MutableState<Status> {
    static STATE: OnceLock<MutableState<Status>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(Status::default()))
}

/// The library's state (a state: the UI follows it).
pub fn status() -> Status {
    status_state().get()
}

/// Asked reads: one more each time; the loader reads once the asking stops.
fn requests() -> &'static MutableState<u64> {
    static STATE: OnceLock<MutableState<u64>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(0))
}

/// The asked read the last finished read answered.
fn answered() -> &'static MutableState<u64> {
    static STATE: OnceLock<MutableState<u64>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(0))
}

/// Whether a read was asked and hasn't finished yet (a state: a folder just added is not read yet).
pub fn reading() -> bool {
    requests().get() != answered().get()
}

/// Asks for the library to be read again (any thread, cheap: the reading is the loader's, on a worker).
pub fn reload() {
    let r = requests();
    r.set(r.peek().wrapping_add(1));
}

thread_local! {
    /// Whether the player's saved queue was restored (once, after the first read; the player is this thread's).
    static RESTORED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Reads the library at the start and on each change (the platform's changes call [`reload`]). In the app's root.
#[kompozable]
pub fn LibraryLoader() {
    DisposableEffect((), || {
        platform::on_library_changed(reload);
        on_dispose(|| {})
    });
    let request = requests().get();
    LaunchedEffect(request, async move {
        // (a change waits for the rest of its burst; the first read doesn't)
        if status_state().peek().checked {
            delay_ms(DEBOUNCE_MS).await;
        }
        if !bridge().is_ready() {
            return;
        }
        crate::settings::bridge_ready();
        let result = with_context_background(Dispatchers::IO, || async { read_platform() }).await;
        take(result);
        answered().set(request);
    });
}

/// What a read of the platform gives: the permission, and with it the library, its lists and the playlists.
pub(crate) struct ReadResult {
    permission: Permission,
    lib: Option<(Arc<Library>, Arc<Views>, Vec<crate::playlists::Playlist>)>,
}

/// Reads the library from the platform (blocking: on a worker).
pub(crate) fn read_platform() -> ReadResult {
    let b = bridge();
    let permission = b.permission();
    if permission != Permission::Granted {
        return ReadResult { permission, lib: None };
    }
    let lib = Library::new(b.query_audio());
    let views = Views::new(&lib);
    let lists = crate::playlists::load(&lib);
    ReadResult { permission, lib: Some((Arc::new(lib), Arc::new(views), lists)) }
}

/// A read's result made the app's (on the UI thread, or the one doing the screen's work).
pub(crate) fn take(result: ReadResult) {
    match result.lib {
        Some((lib, views, lists)) => {
            read(result.permission, Some((lib, views)));
            crate::playlists::set(lists);
        }
        None => read(result.permission, None),
    }
}

/// Forgets the library and that it was read (a test's: Tını just started).
#[doc(hidden)]
pub fn forget_library() {
    install_library(Library::default());
    status_state().set(Status::default());
}

/// Makes `lib` the app's library as a read of the platform would (the permission there): the player told, a `play`
/// held for it handled. A test's (on its thread).
#[doc(hidden)]
pub fn read_library(lib: Library) {
    let views = Views::new(&lib);
    read(Permission::Granted, Some((Arc::new(lib), Arc::new(views))));
}

/// Takes the player's queue as restored already (a test's: its own queue stays as it set it, whichever test reads the
/// library first). On the thread that composes.
#[doc(hidden)]
pub fn skip_restore() {
    RESTORED.with(|r| r.set(true));
}

/// Makes `lib` the app's library (a test's, without the loader).
#[doc(hidden)]
pub fn install_library(lib: Library) {
    let views = Views::new(&lib);
    let lib = Arc::new(lib);
    *LIBRARY.write().unwrap_or_else(|e| e.into_inner()) = lib.clone();
    *VIEWS.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(views);
    forget_saved_covers(&lib);
}

/// After a tags save, the covers of its tracks' old and new albums forgotten once the library was read again (the
/// system's scan done: what was cached before it may be the old picture).
fn forget_saved_covers(lib: &Library) {
    forget_covers(&crate::tags::covers_to_forget(lib));
}

/// Keeps the player's queue (the app leaving the front). Not before the saved one was restored: an empty queue
/// would overwrite it.
pub fn save_queue() {
    if RESTORED.with(|r| r.get()) {
        crate::player::player().save();
    }
}

/// A read's result, on the UI thread.
fn read(permission: Permission, read: Option<(Arc<Library>, Arc<Views>)>) {
    let before = status_state().peek();
    let Some((lib, views)) = read else {
        // (without the permission nothing is read: what was is kept, the explainer shows)
        status_state().set(Status { checked: true, permission, ..before });
        crate::remote::receiver::library_read();
        return;
    };
    *LIBRARY.write().unwrap_or_else(|e| e.into_inner()) = lib.clone();
    *VIEWS.write().unwrap_or_else(|e| e.into_inner()) = views;
    forget_saved_covers(&lib);
    let p = crate::player::player();
    p.library_reloaded(lib.clone());
    if !RESTORED.with(|r| r.replace(true)) {
        p.restore();
    }
    status_state().set(Status {
        checked: true,
        permission,
        loaded: true,
        tracks: lib.tracks.len(),
        revision: before.revision.wrapping_add(1),
    });
    crate::remote::receiver::library_read();
}

// ---- covers ----

/// The covers known on disk, and those asked for and not there: being made, or known to have none. A row looks a
/// cover up here (a hash lookup), never on disk or through the platform once it was asked.
struct Covers {
    found: Mutex<HashSet<(i64, u32)>>,
    asked: Mutex<HashSet<(i64, u32)>>,
    jobs: Mutex<Sender<(i64, String, u32)>>,
}

fn covers() -> &'static Covers {
    static COVERS: OnceLock<Covers> = OnceLock::new();
    COVERS.get_or_init(|| {
        let (jobs, received) = channel::<(i64, String, u32)>();
        std::thread::Builder::new()
            .name("tini-covers".into())
            .spawn(move || {
                for (album_id, uri, size) in received {
                    let path = cover_file(album_id, size);
                    if let Some(dir) = path.parent() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    let part = path.with_extension("part");
                    let made = if tini_konrul::is_remote_uri(&uri) {
                        remote_cover(&uri, size, &part)
                    } else {
                        bridge().cover(album_id, &uri, size, &part)
                    } && std::fs::rename(&part, &path).is_ok();
                    if made {
                        // (found from now on; the UI looks again)
                        let c = covers();
                        c.found.lock().unwrap_or_else(|e| e.into_inner()).insert((album_id, size));
                        c.asked.lock().unwrap_or_else(|e| e.into_inner()).remove(&(album_id, size));
                        let r = cover_revision();
                        r.set(r.peek().wrapping_add(1));
                    } else {
                        let _ = std::fs::remove_file(&part);
                    }
                }
            })
            .expect("tini: the covers' worker");
        Covers { found: Mutex::new(HashSet::new()), asked: Mutex::new(HashSet::new()), jobs: Mutex::new(jobs) }
    })
}

/// A remote track's album cover, asked of its device (`media.thumb`) and written at `out`; false if it has none
/// (`no_thumb`) or can't be asked. Blocking: on the covers' worker.
fn remote_cover(uri: &str, size: u32, out: &std::path::Path) -> bool {
    let Some((device, item)) = tini_konrul::parse_remote_uri(uri) else { return false };
    let params = build_json_object(|o| {
        o.put("device", device.as_str());
        o.put("id", item);
        o.put("kind", "audio");
        o.put("size", size);
    });
    let Ok(answer) = crate::konrul::call("media.thumb", params) else { return false };
    match tini_konrul::base64(&answer, "image") {
        Some(bytes) if !bytes.is_empty() => std::fs::write(out, bytes).is_ok(),
        _ => false,
    }
}

/// One more each time a cover lands on disk: what shows covers reads it, so it looks again.
fn cover_revision() -> &'static MutableState<u64> {
    static STATE: OnceLock<MutableState<u64>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(0))
}

/// `cache_dir()/covers`, asked of the platform once it is ready (before, each time: its answer is a placeholder).
fn covers_dir() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    if let Some(d) = DIR.get() {
        return d.clone();
    }
    let b = bridge();
    let dir = b.cache_dir().join("covers");
    if b.is_ready() {
        let _ = DIR.set(dir.clone());
    }
    dir
}

fn cover_file(album_id: i64, size: u32) -> PathBuf {
    covers_dir().join(format!("{album_id}-{size}.jpg"))
}

/// The album's cover, `size` pixels at most, from the disk cache (`cache_dir()/covers/<album_id>-<size>.jpg`). Not
/// there yet: none now, and a worker asks the platform for it (once: an album without a cover isn't asked again
/// while the app runs); read in a composition, that composition runs again when it lands. The disk is looked at
/// once per cover; after that it is a lookup in memory.
pub fn cover_path(album_id: i64, track_uri: &str, size: u32) -> Option<PathBuf> {
    let _ = cover_revision().get();
    let key = (album_id, size);
    let c = covers();
    if c.found.lock().unwrap_or_else(|e| e.into_inner()).contains(&key) {
        return Some(cover_file(album_id, size));
    }
    if c.asked.lock().unwrap_or_else(|e| e.into_inner()).contains(&key) {
        return None;
    }
    let path = cover_file(album_id, size);
    if path.is_file() {
        c.found.lock().unwrap_or_else(|e| e.into_inner()).insert(key);
        return Some(path);
    }
    if c.asked.lock().unwrap_or_else(|e| e.into_inner()).insert(key) {
        let _ = c.jobs.lock().unwrap_or_else(|e| e.into_inner()).send((album_id, track_uri.to_string(), size));
    }
    None
}

/// Drops these albums' cached covers, every size (their pictures changed): the next draw asks the platform again.
pub fn forget_covers(album_ids: &[i64]) {
    if album_ids.is_empty() {
        return;
    }
    let c = covers();
    {
        let mut found = c.found.lock().unwrap_or_else(|e| e.into_inner());
        let mut asked = c.asked.lock().unwrap_or_else(|e| e.into_inner());
        found.retain(|(id, _)| !album_ids.contains(id));
        asked.retain(|(id, _)| !album_ids.contains(id));
    }
    if let Ok(entries) = std::fs::read_dir(covers_dir()) {
        for e in entries.flatten() {
            let name = e.file_name();
            let Some(name) = name.to_str() else { continue };
            let album = name.strip_suffix(".jpg").and_then(|n| n.rsplit_once('-')).and_then(|(id, _)| id.parse().ok());
            if album.is_some_and(|id: i64| album_ids.contains(&id)) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let r = cover_revision();
    r.set(r.peek().wrapping_add(1));
}
