//! The app's library: read from the platform when the permission is there, read again (500 ms after the last of a
//! burst of changes) whenever the platform says it changed, shared as one `Arc<Library>`; and the albums' covers, a
//! disk cache filled by a worker.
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
use tini_library::Library;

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
        let (permission, lib) = with_context_background(Dispatchers::IO, || async {
            let b = bridge();
            let permission = b.permission();
            if permission != Permission::Granted {
                return (permission, None);
            }
            let lib = Library::new(b.query_audio());
            (permission, Some(Arc::new(lib)))
        })
        .await;
        read(permission, lib);
    });
}

/// Keeps the player's queue (the app leaving the front). Not before the saved one was restored: an empty queue
/// would overwrite it.
pub fn save_queue() {
    if RESTORED.with(|r| r.get()) {
        crate::player::player().save();
    }
}

/// A read's result, on the UI thread.
fn read(permission: Permission, lib: Option<Arc<Library>>) {
    let before = status_state().peek();
    let Some(lib) = lib else {
        // (without the permission nothing is read: what was is kept, the explainer shows)
        status_state().set(Status { checked: true, permission, ..before });
        return;
    };
    *LIBRARY.write().unwrap_or_else(|e| e.into_inner()) = lib.clone();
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
}

// ---- covers ----

/// The covers asked for and not on disk: being made, or known to have none.
struct Covers {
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
                    let made = bridge().cover(album_id, &uri, size, &part) && std::fs::rename(&part, &path).is_ok();
                    if made {
                        // (asked again it is found on disk; the UI looks again)
                        covers().asked.lock().unwrap_or_else(|e| e.into_inner()).remove(&(album_id, size));
                        let r = cover_revision();
                        r.set(r.peek().wrapping_add(1));
                    } else {
                        let _ = std::fs::remove_file(&part);
                    }
                }
            })
            .expect("tini: the covers' worker");
        Covers { asked: Mutex::new(HashSet::new()), jobs: Mutex::new(jobs) }
    })
}

/// One more each time a cover lands on disk: what shows covers reads it, so it looks again.
fn cover_revision() -> &'static MutableState<u64> {
    static STATE: OnceLock<MutableState<u64>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(0))
}

fn cover_file(album_id: i64, size: u32) -> PathBuf {
    bridge().cache_dir().join("covers").join(format!("{album_id}-{size}.jpg"))
}

/// The album's cover, `size` pixels at most, from the disk cache (`cache_dir()/covers/<album_id>-<size>.jpg`). Not
/// there yet: none now, and a worker asks the platform for it (once: an album without a cover isn't asked again
/// while the app runs); read in a composition, that composition runs again when it lands.
pub fn cover_path(album_id: i64, track_uri: &str, size: u32) -> Option<PathBuf> {
    let _ = cover_revision().get();
    let path = cover_file(album_id, size);
    if path.is_file() {
        return Some(path);
    }
    let c = covers();
    if c.asked.lock().unwrap_or_else(|e| e.into_inner()).insert((album_id, size)) {
        let _ = c.jobs.lock().unwrap_or_else(|e| e.into_inner()).send((album_id, track_uri.to_string(), size));
    }
    None
}
