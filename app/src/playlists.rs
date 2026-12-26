//! The saved playlists: M3U files in `Music/Playlists`, read through the platform. The file is the truth: nothing of
//! a list is kept but what was read from it, and every edit reads the file fresh, changes it and writes it back
//! (`tini_library::M3u` keeps the lines Tını doesn't understand). A list another app made is written after the
//! user's consent; a list that isn't UTF-8 is never rewritten.

use crate::library::library;
use crate::platform::{PlaylistFile, Written, bridge};
use kompoz::prelude::*;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};
use tini_library::{Library, M3u, PLAYLIST_DIR, decode, extinf, file_name, fold, list_name, relative, resolve};

use crate::Res;

/// A playlist as read from its file.
#[derive(Clone, Debug, PartialEq)]
pub struct Playlist {
    pub id: String,
    /// The file's name without its extension.
    pub name: String,
    /// Tını made it.
    pub own: bool,
    /// False for a list that isn't UTF-8, or whose change the user refused.
    pub editable: bool,
    pub entries: Vec<Entry>,
}

/// One line of a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The library track the path resolves to; `None`: its file is gone (or isn't the phone's).
    pub track: Option<i64>,
    /// The `#EXTINF` label, else the path's file name.
    pub label: String,
}

/// Why an edit wasn't made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Blank,
    Exists,
    ReadOnly,
    /// The file is not what the screen showed; it was read again.
    Changed,
    Failed,
}

/// The snackbar's text of a refusal.
pub fn refusal_text(r: Refusal) -> kompoz::resources::StringResource {
    match r {
        Refusal::Blank => Res::string::playlist_blank(),
        Refusal::Exists => Res::string::playlist_exists(),
        Refusal::ReadOnly => Res::string::playlist_read_only(),
        Refusal::Changed => Res::string::playlist_changed(),
        Refusal::Failed => Res::string::playlist_failed(),
    }
}

/// Tells the user of a refusal.
pub fn tell(r: Refusal) {
    crate::ui::shell::notify(crate::ui::shell::Message::Playlist(r));
}

/// One more on each change of the lists (a state: what reads [`all`] follows it).
fn revision() -> &'static MutableState<u64> {
    static STATE: OnceLock<MutableState<u64>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(0))
}

thread_local! {
    /// The lists, on the UI thread (the one that sets and reads them).
    static LISTS: RefCell<Rc<Vec<Playlist>>> = RefCell::new(Rc::new(Vec::new()));
}

/// The lists, by name (read in a composition, it runs again when they change).
pub fn all() -> Rc<Vec<Playlist>> {
    let _ = revision().get();
    LISTS.with(|l| l.borrow().clone())
}

pub fn get(id: &str) -> Option<Playlist> {
    all().iter().find(|p| p.id == id).cloned()
}

/// The lists whose change the user refused, for this run.
fn refused() -> &'static Mutex<HashSet<String>> {
    static REFUSED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    REFUSED.get_or_init(|| Mutex::new(HashSet::new()))
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What a read of one entry's path gives.
fn entry_of(lib: &Library, item: &tini_library::M3uItem) -> Entry {
    let track = resolve(PLAYLIST_DIR, &item.path).and_then(|p| lib.by_path(&p));
    let label = match item.label() {
        Some(l) if !l.trim().is_empty() => l.to_string(),
        _ => item.path.replace('\\', "/").rsplit('/').next().unwrap_or("").to_string(),
    };
    Entry { track, label }
}

/// Reads every list through the platform (blocking: the loader's worker, or an edit's thread).
pub fn load(lib: &Library) -> Vec<Playlist> {
    let b = bridge();
    let refused = lock(refused()).clone();
    let mut lists: Vec<Playlist> = b
        .playlists()
        .into_iter()
        .map(|f| {
            let bytes = b.read_playlist(&f.id).unwrap_or_default();
            let text = decode(&bytes);
            let editable = text.is_some() && !refused.contains(&f.id);
            // (not UTF-8: read with every byte a char, so the paths that are ASCII still resolve)
            let text = text.unwrap_or_else(|| bytes.iter().map(|&c| c as char).collect());
            let entries = M3u::parse(&text).items().iter().map(|i| entry_of(lib, i)).collect();
            Playlist { name: list_name(&f.name).to_string(), id: f.id, own: f.own, editable, entries }
        })
        .collect();
    lists.sort_by_key(|p| fold(&p.name));
    lists
}

/// Takes `lists` as the current ones (the UI thread).
pub fn set(lists: Vec<Playlist>) {
    LISTS.with(|l| *l.borrow_mut() = Rc::new(lists));
    let r = revision();
    r.set(r.peek().wrapping_add(1));
}

/// Reads the lists again.
pub fn reload() {
    set(load(&library()));
}

/// An edit waiting for the user's consent.
#[derive(Clone)]
enum Pending {
    Write { id: String, name: String, text: String },
    Rename { id: String, name: String },
    Trash { id: String },
}

impl Pending {
    fn id(&self) -> &str {
        match self {
            Pending::Write { id, .. } | Pending::Rename { id, .. } | Pending::Trash { id } => id,
        }
    }
}

fn pending() -> &'static Mutex<Option<Pending>> {
    static PENDING: OnceLock<Mutex<Option<Pending>>> = OnceLock::new();
    PENDING.get_or_init(|| Mutex::new(None))
}

/// Runs `p` against the platform: done (reloaded), waiting for consent (asked), or failed.
fn run(p: Pending) -> Result<(), Refusal> {
    let b = bridge();
    let written = match &p {
        Pending::Write { id, name, text } => b.write_playlist(Some(id), name, text),
        Pending::Rename { id, name } => b.rename_playlist(id, name),
        Pending::Trash { id } => b.trash_playlist(id),
    };
    match written {
        Written::Done(_) => {
            reload();
            Ok(())
        }
        Written::NeedsConsent => {
            let trash = matches!(p, Pending::Trash { .. });
            let id = p.id().to_string();
            *lock(pending()) = Some(p);
            b.ask_consent(&id, trash);
            Ok(())
        }
        Written::Failed => Err(Refusal::Failed),
    }
}

/// The user's answer to the system's consent dialog. Granted: the waiting edit is made (a trash was made by the
/// system's own request: the lists are read again). Refused: the list is read-only for this run.
pub fn consented(granted: bool) {
    let Some(p) = lock(pending()).take() else { return };
    if !granted {
        lock(refused()).insert(p.id().to_string());
        reload();
        tell(Refusal::ReadOnly);
        return;
    }
    if matches!(p, Pending::Trash { .. }) {
        reload();
        return;
    }
    // (once: a second ask for the same edit means the consent didn't take)
    let b = bridge();
    let written = match &p {
        Pending::Write { id, name, text } => b.write_playlist(Some(id), name, text),
        Pending::Rename { id, name } => b.rename_playlist(id, name),
        Pending::Trash { .. } => return,
    };
    match written {
        Written::Done(_) => reload(),
        Written::NeedsConsent => {
            lock(refused()).insert(p.id().to_string());
            reload();
            tell(Refusal::ReadOnly);
        }
        Written::Failed => tell(Refusal::Failed),
    }
}

fn file_of(id: &str) -> Option<PlaylistFile> {
    bridge().playlists().into_iter().find(|f| f.id == id)
}

/// A list's file as `name` asks it, refused when blank or when another file has the name (any case).
fn target_name(name: &str, except: Option<&str>) -> Result<String, Refusal> {
    let file = file_name(name).ok_or(Refusal::Blank)?;
    let key = list_name(&file).to_lowercase();
    let taken = bridge()
        .playlists()
        .iter()
        .any(|f| Some(f.id.as_str()) != except && list_name(&f.name).to_lowercase() == key);
    if taken { Err(Refusal::Exists) } else { Ok(file) }
}

fn item_for(lib: &Library, id: i64) -> Option<(String, (u64, String))> {
    let t = lib.get(id)?;
    Some((relative(PLAYLIST_DIR, &t.path), extinf(t)))
}

/// Makes a list `name` of the library tracks among `ids`; its id.
pub fn create(name: &str, ids: &[i64]) -> Result<String, Refusal> {
    let file = target_name(name, None)?;
    let lib = library();
    let mut m = M3u::new();
    for &id in ids {
        if let Some((path, info)) = item_for(&lib, id) {
            m.push(path, Some(info));
        }
    }
    match bridge().write_playlist(None, &file, &m.to_text()) {
        Written::Done(id) => {
            reload();
            Ok(id)
        }
        _ => Err(Refusal::Failed),
    }
}

/// Reads the list fresh and applies `change` to it; written back (or waiting for consent).
fn edit(id: &str, change: impl FnOnce(&mut M3u, &Library) -> Result<(), Refusal>) -> Result<(), Refusal> {
    if lock(refused()).contains(id) {
        return Err(Refusal::ReadOnly);
    }
    let bytes = bridge().read_playlist(id).ok_or(Refusal::Failed)?;
    let text = decode(&bytes).ok_or(Refusal::ReadOnly)?;
    let mut m = M3u::parse(&text);
    let lib = library();
    if let Err(r) = change(&mut m, &lib) {
        if r == Refusal::Changed {
            reload();
        }
        return Err(r);
    }
    let name = file_of(id).map(|f| f.name).unwrap_or_default();
    run(Pending::Write { id: id.to_string(), name, text: m.to_text() })
}

/// Whether the fresh item at `index` is the entry the screen showed.
fn same(lib: &Library, m: &M3u, shown: &[Entry], index: usize) -> bool {
    match (m.items().get(index), shown.get(index)) {
        (Some(item), Some(shown)) => {
            let now = entry_of(lib, item);
            match shown.track {
                Some(_) => now.track == shown.track,
                None => now.track.is_none() && now.label == shown.label,
            }
        }
        _ => false,
    }
}

/// Adds the library tracks among `ids` at the end.
pub fn add(id: &str, ids: &[i64]) -> Result<(), Refusal> {
    edit(id, |m, lib| {
        for &t in ids {
            if let Some((path, info)) = item_for(lib, t) {
                m.push(path, Some(info));
            }
        }
        Ok(())
    })
}

/// Takes out the entry at `index` of the list as shown.
pub fn remove(id: &str, index: usize) -> Result<(), Refusal> {
    let shown = get(id).map(|p| p.entries).unwrap_or_default();
    edit(id, |m, lib| {
        if !same(lib, m, &shown, index) {
            return Err(Refusal::Changed);
        }
        m.remove(index);
        Ok(())
    })
}

/// Moves the entry at `from` of the list as shown, to end at `to`.
pub fn move_entry(id: &str, from: usize, to: usize) -> Result<(), Refusal> {
    let shown = get(id).map(|p| p.entries).unwrap_or_default();
    edit(id, |m, lib| {
        if !same(lib, m, &shown, from) || to >= m.items().len() {
            return Err(Refusal::Changed);
        }
        m.move_item(from, to);
        Ok(())
    })
}

pub fn rename(id: &str, name: &str) -> Result<(), Refusal> {
    let file = target_name(name, Some(id))?;
    run(Pending::Rename { id: id.to_string(), name: file })
}

/// Moves the list's file to the trash.
pub fn delete(id: &str) -> Result<(), Refusal> {
    run(Pending::Trash { id: id.to_string() })
}
