//! The saved playlists: M3U files in `Music/Playlists`, read through the platform. The file is the truth: nothing of
//! a list is kept but what was read from it, and every edit reads the file fresh, changes it and writes it back
//! (`tini_library::M3u` keeps the lines Tını doesn't understand). A list another app made is written after the
//! user's consent; a list that isn't UTF-8 is never rewritten.

use crate::library::library;
use crate::platform::{PlaylistFile, Written, bridge};
use kompoz::prelude::*;
use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};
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
    /// The edit waits for the user's consent (the system's dialog is up), or another one still does.
    Pending,
}

/// The snackbar's text of a refusal (`None`: nothing to say, the system's dialog is up).
pub fn refusal_text(r: Refusal) -> Option<kompoz::resources::StringResource> {
    Some(match r {
        Refusal::Blank => Res::string::playlist_blank(),
        Refusal::Exists => Res::string::playlist_exists(),
        Refusal::ReadOnly => Res::string::playlist_read_only(),
        Refusal::Changed => Res::string::playlist_changed(),
        Refusal::Failed => Res::string::playlist_failed(),
        Refusal::Pending => return None,
    })
}

/// Tells the user of a refusal.
pub fn tell(r: Refusal) {
    if r != Refusal::Pending {
        crate::ui::shell::notify(crate::ui::shell::Message::Playlist(r));
    }
}

fn state() -> &'static MutableState<Arc<Vec<Playlist>>> {
    static STATE: OnceLock<MutableState<Arc<Vec<Playlist>>>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(Arc::new(Vec::new())))
}

/// The lists, by name (a state: the UI follows it).
pub fn all() -> Arc<Vec<Playlist>> {
    state().get()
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
    let mut readable = 0;
    let mut lists: Vec<Playlist> = b
        .playlists()
        .into_iter()
        .map(|f| {
            let read = b.read_playlist(&f.id);
            readable += usize::from(read.is_some());
            let bytes = read.clone().unwrap_or_default();
            let text = decode(&bytes);
            // (unreadable: Tını can't tell what is in it, so it doesn't invite edits)
            let editable = read.is_some() && text.is_some() && !refused.contains(&f.id);
            // (not UTF-8: read with every byte a char, so the paths that are ASCII still resolve)
            let text = text.unwrap_or_else(|| bytes.iter().map(|&c| c as char).collect());
            let entries = M3u::parse(&text).items().iter().map(|i| entry_of(lib, i)).collect();
            Playlist { name: list_name(&f.name).to_string(), id: f.id, own: f.own, editable, entries }
        })
        .collect();
    b.log(&format!("playlists: {readable} read"));
    lists.sort_by_key(|p| fold(&p.name));
    lists
}

/// Takes `lists` as the current ones.
pub fn set(lists: Vec<Playlist>) {
    state().set(Arc::new(lists));
}

/// Reads the lists again.
pub fn reload() {
    set(load(&library()));
}

/// What an edit does to a list.
#[derive(Clone)]
enum Op {
    Add(Vec<i64>),
    Remove { index: usize, shown: Vec<Entry> },
    Move { from: usize, to: usize, shown: Vec<Entry> },
    Rename(String),
    Trash,
}

/// An edit waiting for the user's consent: made again on the file as it is once the user agrees.
struct Pending {
    id: String,
    op: Op,
}

fn pending() -> &'static Mutex<Option<Pending>> {
    static PENDING: OnceLock<Mutex<Option<Pending>>> = OnceLock::new();
    PENDING.get_or_init(|| Mutex::new(None))
}

/// The edit's refusal when the platform wants the user's consent: asked, or (another one waits) refused.
fn needs_consent(id: &str, op: Op, retry: bool) -> Result<(), Refusal> {
    if retry {
        // (a second ask for the same edit means the consent didn't take)
        lock(refused()).insert(id.to_string());
        reload();
        return Err(Refusal::ReadOnly);
    }
    let trash = matches!(op, Op::Trash);
    {
        let mut p = lock(pending());
        if p.is_some() {
            return Err(Refusal::Pending);
        }
        *p = Some(Pending { id: id.to_string(), op });
    }
    bridge().ask_consent(id, trash);
    Err(Refusal::Pending)
}

/// Makes the edit on the list's file as it is now: read fresh, checked, changed, written, the lists read again.
fn apply(id: &str, op: Op, retry: bool) -> Result<(), Refusal> {
    let b = bridge();
    if lock(refused()).contains(id) {
        return Err(Refusal::ReadOnly);
    }
    let bytes = b.read_playlist(id);
    // (a list that isn't UTF-8 is never changed, nor renamed, nor trashed)
    if bytes.as_deref().is_some_and(|x| decode(x).is_none()) {
        return Err(Refusal::ReadOnly);
    }
    let written = match &op {
        Op::Rename(name) => {
            let file = file_of(id).ok_or(Refusal::Failed)?;
            let target = target_name(name, Some(id), list_name_ext(&file.name))?;
            b.rename_playlist(id, &target)
        }
        Op::Trash => b.trash_playlist(id),
        _ => {
            let bytes = bytes.ok_or(Refusal::Failed)?;
            let bom = bytes.starts_with(&[0xEF, 0xBB, 0xBF]);
            let text = decode(&bytes).ok_or(Refusal::ReadOnly)?;
            let mut m = M3u::parse(&text);
            let lib = library();
            let changed = match &op {
                Op::Add(ids) => {
                    for &t in ids {
                        if let Some((path, info)) = item_for(&lib, t) {
                            m.push(path, Some(info));
                        }
                    }
                    Ok(())
                }
                Op::Remove { index, shown } => {
                    if same(&lib, &m, shown, *index) {
                        m.remove(*index);
                        Ok(())
                    } else {
                        Err(Refusal::Changed)
                    }
                }
                Op::Move { from, to, shown } => {
                    if same(&lib, &m, shown, *from) && *to < m.items().len() {
                        m.move_item(*from, *to);
                        Ok(())
                    } else {
                        Err(Refusal::Changed)
                    }
                }
                _ => Ok(()),
            };
            if let Err(r) = changed {
                reload();
                return Err(r);
            }
            let name = file_of(id).map(|f| f.name).unwrap_or_default();
            // (a BOM the file had stays)
            let out = if bom { format!("\u{feff}{}", m.to_text()) } else { m.to_text() };
            b.write_playlist(Some(id), &name, &out)
        }
    };
    match written {
        Written::Done(_) => {
            reload();
            Ok(())
        }
        Written::NeedsConsent => needs_consent(id, op, retry),
        Written::Failed => Err(Refusal::Failed),
    }
}

/// The user's answer to the system's consent dialog. Granted: the waiting edit is made again on the file as it is
/// (a trash was made by the system's own request: the lists are read again). Refused: the list is read-only for
/// this run.
pub fn consented(granted: bool) {
    let Some(p) = lock(pending()).take() else { return };
    if !granted {
        lock(refused()).insert(p.id);
        reload();
        tell(Refusal::ReadOnly);
        return;
    }
    if matches!(p.op, Op::Trash) {
        reload();
        return;
    }
    let added = matches!(p.op, Op::Add(_));
    match apply(&p.id, p.op, true) {
        Ok(()) if added => {
            if let Some(l) = get(&p.id) {
                crate::ui::shell::notify(crate::ui::shell::Message::AddedTo(l.name));
            }
        }
        Ok(()) => {}
        Err(r) => tell(r),
    }
}

fn file_of(id: &str) -> Option<PlaylistFile> {
    bridge().playlists().into_iter().find(|f| f.id == id)
}

/// The extension of a list's file name (with its dot), empty when it has none of the known ones.
fn list_name_ext(file: &str) -> &str {
    &file[list_name(file).len()..]
}

/// A list's file as `name` asks it (keeping `ext`, `.m3u8` if empty), refused when blank or when another file has
/// the name (any case).
fn target_name(name: &str, except: Option<&str>, ext: &str) -> Result<String, Refusal> {
    let file = file_name(name).ok_or(Refusal::Blank)?;
    let stem = list_name(&file).to_string();
    let key = stem.to_lowercase();
    let taken = bridge()
        .playlists()
        .iter()
        .any(|f| Some(f.id.as_str()) != except && list_name(&f.name).to_lowercase() == key);
    if taken {
        return Err(Refusal::Exists);
    }
    Ok(format!("{stem}{}", if ext.is_empty() { ".m3u8" } else { ext }))
}

fn item_for(lib: &Library, id: i64) -> Option<(String, (u64, String))> {
    let t = lib.get(id)?;
    Some((relative(PLAYLIST_DIR, &t.path), extinf(t)))
}

/// Makes a list `name` of the library tracks among `ids`; its id.
pub fn create(name: &str, ids: &[i64]) -> Result<String, Refusal> {
    let file = target_name(name, None, "")?;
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

fn shown_of(id: &str) -> Vec<Entry> {
    get(id).map(|p| p.entries).unwrap_or_default()
}

/// Adds the library tracks among `ids` at the end.
pub fn add(id: &str, ids: &[i64]) -> Result<(), Refusal> {
    apply(id, Op::Add(ids.to_vec()), false)
}

/// Takes out the entry at `index` of the list as shown.
pub fn remove(id: &str, index: usize) -> Result<(), Refusal> {
    apply(id, Op::Remove { index, shown: shown_of(id) }, false)
}

/// Moves the entry at `from` of the list as shown, to end at `to`.
pub fn move_entry(id: &str, from: usize, to: usize) -> Result<(), Refusal> {
    apply(id, Op::Move { from, to, shown: shown_of(id) }, false)
}

/// Renames the list's file, keeping its extension.
pub fn rename(id: &str, name: &str) -> Result<(), Refusal> {
    apply(id, Op::Rename(name.to_string()), false)
}

/// Moves the list's file to the trash.
pub fn delete(id: &str) -> Result<(), Refusal> {
    apply(id, Op::Trash, false)
}
