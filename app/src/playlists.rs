//! The saved playlists: M3U files in the platform's playlist folder (Android's `Music/Playlists`, the desktop's
//! `<XDG Music>/Playlists`), read through the platform. The file is the truth: nothing of
//! a list is kept but what was read from it, and every edit reads the file fresh, changes it and writes it back
//! (`tini_library::M3u` keeps the lines Tını doesn't understand). A list another app made is written after the
//! user's consent; a list that isn't UTF-8 is never rewritten.

use crate::library::library;
use crate::platform::{PlaylistFile, Written, bridge};
use kompoz::prelude::*;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use tini_library::{Library, M3u, decode, entry_path, extinf, file_name, fold, list_name, resolve};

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
    pub cover: Cover,
    /// The file has an `#EXTIMG` line (its picture readable or not).
    pub has_picture_line: bool,
}

/// What a list shows as its picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cover {
    /// A cached copy of the picture its `#EXTIMG` line names (shown by path).
    Picture(PathBuf),
    /// Up to four `(album_id, track uri)` of the first distinct albums among its found entries (empty: none).
    Albums(Vec<(i64, String)>),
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

/// Where the platform keeps the lists and their pictures, asked once for a read or an edit.
struct Places {
    /// The lists' folder (a library path).
    lists: String,
    /// Tını's own pictures' folder (a library path).
    covers: String,
    roots: Vec<String>,
}

impl Places {
    fn now() -> Places {
        let b = bridge();
        Places { lists: b.playlist_dir(), covers: b.cover_dir(), roots: b.storage_roots() }
    }

    /// A list's entry as a library path.
    fn resolve(&self, entry: &str) -> Option<String> {
        let roots: Vec<&str> = self.roots.iter().map(String::as_str).collect();
        resolve(&self.lists, entry, &roots)
    }

    /// The library `path` as a list's entry.
    fn entry(&self, path: &str) -> String {
        let roots: Vec<&str> = self.roots.iter().map(String::as_str).collect();
        entry_path(&self.lists, path, &roots)
    }

    /// Tını's own picture of the list file `file`.
    fn own_picture(&self, file: &str) -> String {
        format!("{}/{}.jpg", self.covers, list_name(file))
    }
}

/// What a read of one entry's path gives.
fn entry_of(lib: &Library, at: &Places, item: &tini_library::M3uItem) -> Entry {
    let track = at.resolve(&item.path).and_then(|p| lib.by_path(&p));
    let label = match item.label() {
        Some(l) if !l.trim().is_empty() => l.to_string(),
        _ => item.path.replace('\\', "/").rsplit('/').next().unwrap_or("").to_string(),
    };
    Entry { track, label }
}

/// The library path of the picture a list's `#EXTIMG` line names.
fn image_path(at: &Places, m: &M3u) -> Option<String> {
    at.resolve(m.image()?)
}

/// Tını's own picture of the list file `file`: the path, when `image` is exactly that.
fn own_picture(at: &Places, file: &str, image: Option<&str>) -> Option<String> {
    let own = at.own_picture(file);
    (image == Some(own.as_str())).then_some(own)
}

/// The picture's bytes cached under the cache dir, named by their content so a changed picture is a new path.
fn cached_picture(path: &str, bytes: &[u8]) -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut h);
    bytes.hash(&mut h);
    let dir = bridge().cache_dir().join("playlist-covers");
    let file = dir.join(format!("{:016x}.jpg", h.finish()));
    if !file.is_file() {
        std::fs::create_dir_all(&dir).ok()?;
        std::fs::write(&file, bytes).ok()?;
    }
    Some(file)
}

/// The pictures read, by library path: their cached copies. Kept through an edit's reload (so a swipe doesn't read
/// every list's picture again); a picture Tını saves, renames or trashes is forgotten, and the loader's read starts
/// afresh. A picture that couldn't be read isn't kept: it is asked for again.
fn pictures() -> &'static Mutex<HashMap<String, PathBuf>> {
    static PICTURES: OnceLock<Mutex<HashMap<String, PathBuf>>> = OnceLock::new();
    PICTURES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn forget_picture(path: &str) {
    lock(pictures()).remove(path);
}

/// The cached copy of the picture at `path`, read once.
fn picture_of(path: &str) -> Option<PathBuf> {
    if let Some(p) = lock(pictures()).get(path).filter(|p| p.is_file()) {
        return Some(p.clone());
    }
    let bytes = bridge().read_image(path)?;
    let cached = cached_picture(path, &bytes)?;
    lock(pictures()).insert(path.to_string(), cached.clone());
    Some(cached)
}

fn save_image(path: &str, jpeg: &[u8]) -> Written {
    forget_picture(path);
    bridge().save_image(path, jpeg)
}

fn rename_image(from: &str, to: &str) -> Written {
    forget_picture(from);
    forget_picture(to);
    bridge().rename_image(from, to)
}

fn trash_image(path: &str) -> Written {
    forget_picture(path);
    bridge().trash_image(path)
}

fn cover_of(lib: &Library, at: &Places, m: &M3u, entries: &[Entry]) -> Cover {
    let picture = image_path(at, m).and_then(|p| picture_of(&p));
    if let Some(p) = picture {
        return Cover::Picture(p);
    }
    let mut albums: Vec<(i64, String)> = Vec::new();
    for t in entries.iter().filter_map(|e| e.track).filter_map(|id| lib.get(id)) {
        if albums.len() == 4 {
            break;
        }
        if !albums.iter().any(|(a, _)| *a == t.album_id) {
            albums.push((t.album_id, t.uri.clone()));
        }
    }
    Cover::Albums(albums)
}

/// Reads every list and its picture through the platform (blocking: the loader's worker).
pub fn load(lib: &Library) -> Vec<Playlist> {
    lock(pictures()).clear();
    read_all(lib)
}

/// Reads every list through the platform, the pictures already read taken as they are (an edit's reload).
fn read_all(lib: &Library) -> Vec<Playlist> {
    let b = bridge();
    let at = Places::now();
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
            let m = M3u::parse(&text);
            let entries: Vec<Entry> = m.items().iter().map(|i| entry_of(lib, &at, i)).collect();
            let cover = cover_of(lib, &at, &m, &entries);
            let has_picture_line = m.image().is_some();
            Playlist { name: list_name(&f.name).to_string(), id: f.id, own: f.own, editable, entries, cover, has_picture_line }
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
    set(read_all(&library()));
}

/// What an edit does to a list.
#[derive(Clone)]
enum Op {
    Add(Vec<i64>),
    /// Files' absolute paths, written as they are (pasted from Konrul: maybe not in the library yet).
    AddPaths(Vec<String>),
    Remove { index: usize, shown: Vec<Entry> },
    Move { from: usize, to: usize, shown: Vec<Entry> },
    Rename(String),
    Trash,
    /// The `#EXTIMG` line: `Some(library path of the picture)`, or `None` to drop it.
    Image(Option<String>),
}

/// An edit waiting for the user's consent: made again on the file as it is once the user agrees.
struct Pending {
    id: String,
    op: Op,
    /// Tını's own picture to trash with the list once the system has trashed it.
    picture: Option<String>,
    /// A picture just saved for the list, taken back if the edit that links it doesn't happen.
    saved: Option<String>,
}

fn pending() -> &'static Mutex<Option<Pending>> {
    static PENDING: OnceLock<Mutex<Option<Pending>>> = OnceLock::new();
    PENDING.get_or_init(|| Mutex::new(None))
}

/// The edit's refusal when the platform wants the user's consent: asked, or (another one waits) refused.
fn needs_consent(id: &str, op: Op, retry: bool, picture: Option<String>) -> Result<(), Refusal> {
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
        *p = Some(Pending { id: id.to_string(), op, picture, saved: None });
    }
    bridge().ask_consent(id, trash);
    Err(Refusal::Pending)
}

/// Makes the edit on the list's file as it is now: read fresh, checked, changed, written, the lists read again. One
/// edit at a time (a chosen picture is linked off the UI thread): none overwrites another's write.
fn apply(id: &str, op: Op, retry: bool) -> Result<(), Refusal> {
    static EDITING: Mutex<()> = Mutex::new(());
    let _one = lock(&EDITING);
    apply_now(id, op, retry)
}

fn apply_now(id: &str, op: Op, retry: bool) -> Result<(), Refusal> {
    let b = bridge();
    let at = Places::now();
    if lock(refused()).contains(id) {
        return Err(Refusal::ReadOnly);
    }
    let bytes = b.read_playlist(id);
    // (a list that isn't UTF-8 is never changed, nor renamed, nor trashed)
    if bytes.as_deref().is_some_and(|x| decode(x).is_none()) {
        return Err(Refusal::ReadOnly);
    }
    // (the list's file now, asked once; and Tını's own picture of the list, which goes with it)
    let file = file_of(id);
    let own = file.as_ref().and_then(|f| {
        let m = M3u::parse(&decode(bytes.as_deref()?)?);
        own_picture(&at, &f.name, image_path(&at, &m).as_deref())
    });
    let mut renamed_to = String::new();
    let written = match &op {
        Op::Rename(name) => {
            let file = file.as_ref().ok_or(Refusal::Failed)?;
            let target = target_name(name, Some(id), list_name_ext(&file.name))?;
            renamed_to = target.clone();
            if case_only(&file.name, &target) {
                // (through a name of its own: the phone's storage takes `yol` for `Yol`, and leaves the name as it was)
                let tmp = format!("{}.tini{}", list_name(&target), list_name_ext(&target));
                match b.rename_playlist(id, &tmp) {
                    Written::Done(tmp_id) => match b.rename_playlist(&tmp_id, &target) {
                        Written::Done(new_id) => Written::Done(new_id),
                        _ => {
                            b.rename_playlist(&tmp_id, &file.name);
                            Written::Failed
                        }
                    },
                    other => other,
                }
            } else {
                b.rename_playlist(id, &target)
            }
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
                        if let Some((path, info)) = item_for(&lib, &at, t) {
                            m.push(path, Some(info));
                        }
                    }
                    Ok(())
                }
                Op::AddPaths(paths) => {
                    for p in paths {
                        let path = p.trim_start_matches('/');
                        m.push(at.entry(path), lib.by_path(path).and_then(|t| lib.get(t)).map(extinf));
                    }
                    Ok(())
                }
                Op::Remove { index, shown } => {
                    if same(&lib, &at, &m, shown, *index) {
                        m.remove(*index);
                        Ok(())
                    } else {
                        Err(Refusal::Changed)
                    }
                }
                Op::Move { from, to, shown } => {
                    if same(&lib, &at, &m, shown, *from) && *to < m.items().len() {
                        m.move_item(*from, *to);
                        Ok(())
                    } else {
                        Err(Refusal::Changed)
                    }
                }
                Op::Image(path) => {
                    m.set_image(path.as_deref().map(|p| at.entry(p)));
                    Ok(())
                }
                _ => Ok(()),
            };
            if let Err(r) = changed {
                reload();
                return Err(r);
            }
            let name = file.map(|f| f.name).unwrap_or_default();
            // (a BOM the file had stays)
            let out = if bom { format!("\u{feff}{}", m.to_text()) } else { m.to_text() };
            b.write_playlist(Some(id), &name, &out)
        }
    };
    match written {
        Written::Done(new_id) => {
            match &op {
                Op::Rename(_) => move_picture(&new_id, &renamed_to, own),
                Op::Trash => {
                    if let Some(p) = own {
                        trash_image(&p);
                    }
                }
                Op::Image(None) => {
                    if let Some(p) = own {
                        trash_image(&p);
                    }
                }
                _ => {}
            }
            reload();
            Ok(())
        }
        Written::NeedsConsent => needs_consent(id, op, retry, own),
        Written::Failed => Err(Refusal::Failed),
    }
}

/// A picture moved from `from` to `to`; one whose names differ only in case goes through a name of its own (the
/// phone's storage calls `yol.jpg` taken by `Yol.jpg`), and is put back if the second step fails.
fn move_image(from: &str, to: &str) -> bool {
    if !case_only(from, to) {
        return matches!(rename_image(from, to), Written::Done(_));
    }
    let tmp = format!("{}.tini.jpg", to.strip_suffix(".jpg").unwrap_or(to).to_lowercase());
    matches!(rename_image(from, &tmp), Written::Done(_))
        && (matches!(rename_image(&tmp, to), Written::Done(_)) || {
            rename_image(&tmp, from);
            false
        })
}

/// After a list's rename: Tını's own picture `own` takes the list's new name and the list's line follows it (a
/// best effort: a picture that can't be moved stays where it is, its line unchanged).
fn move_picture(new_id: &str, file_name: &str, own: Option<String>) {
    let Some(old) = own else { return };
    let b = bridge();
    let at = Places::now();
    let new = at.own_picture(file_name);
    let moved = new != old && move_image(&old, &new);
    if !moved {
        return;
    }
    let linked = (|| {
        let bytes = b.read_playlist(new_id)?;
        let mut m = M3u::parse(&decode(&bytes)?);
        m.set_image(Some(at.entry(&new)));
        let bom = bytes.starts_with(&[0xEF, 0xBB, 0xBF]);
        let out = if bom { format!("\u{feff}{}", m.to_text()) } else { m.to_text() };
        matches!(b.write_playlist(Some(new_id), file_name, &out), Written::Done(_)).then_some(())
    })();
    if linked.is_none() {
        // (the line still names the old picture: it goes back, the way it came)
        move_image(&new, &old);
    }
}

/// The user's answer to the system's consent dialog. Granted: the waiting edit is made again on the file as it is
/// (a trash was made by the system's own request: the lists are read again). Refused: the list is read-only for
/// this run.
pub fn consented(granted: bool) {
    let Some(p) = lock(pending()).take() else { return };
    if !granted {
        if let Some(pic) = &p.saved {
            trash_image(pic);
        }
        lock(refused()).insert(p.id);
        reload();
        tell(Refusal::ReadOnly);
        return;
    }
    if matches!(p.op, Op::Trash) {
        if let Some(pic) = p.picture {
            trash_image(&pic);
        }
        reload();
        return;
    }
    let added = matches!(p.op, Op::Add(_) | Op::AddPaths(_));
    let saved = p.saved.clone();
    match apply(&p.id, p.op, true) {
        Ok(()) if added => {
            if let Some(l) = get(&p.id) {
                crate::ui::shell::notify(crate::ui::shell::Message::AddedTo(l.name));
            }
        }
        Ok(()) => {}
        Err(r) => {
            if let Some(pic) = &saved {
                trash_image(pic);
            }
            tell(r)
        }
    }
}

fn file_of(id: &str) -> Option<PlaylistFile> {
    bridge().playlists().into_iter().find(|f| f.id == id)
}

/// Whether `a` and `b` differ only in case (one name to storage that ignores case).
fn case_only(a: &str, b: &str) -> bool {
    a != b && a.to_lowercase() == b.to_lowercase()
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

fn item_for(lib: &Library, at: &Places, id: i64) -> Option<(String, (u64, String))> {
    let t = lib.get(id)?;
    Some((at.entry(&t.path), extinf(t)))
}

/// Makes a list `name` of the library tracks among `ids`; its id.
pub fn create(name: &str, ids: &[i64]) -> Result<String, Refusal> {
    let file = target_name(name, None, "")?;
    let lib = library();
    let at = Places::now();
    let mut m = M3u::new();
    for &id in ids {
        if let Some((path, info)) = item_for(&lib, &at, id) {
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
fn same(lib: &Library, at: &Places, m: &M3u, shown: &[Entry], index: usize) -> bool {
    match (m.items().get(index), shown.get(index)) {
        (Some(item), Some(shown)) => {
            let now = entry_of(lib, at, item);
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

/// Adds the files at absolute `paths` at the end (pasted from Konrul: their tracks maybe not read yet).
pub fn add_paths(id: &str, paths: &[String]) -> Result<(), Refusal> {
    apply(id, Op::AddPaths(paths.to_vec()), false)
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

/// Opens the system's photo picker for the list's picture (a read-only list is told so instead, and so is a pick
/// that couldn't be saved now: another list's consent still waits).
pub fn choose_cover(id: &str) {
    if !get(id).is_some_and(|p| p.editable) {
        return tell(Refusal::ReadOnly);
    }
    if lock(pending()).is_some() {
        return tell(Refusal::Failed);
    }
    crate::picker::set(crate::picker::PickFor::PlaylistCover(id.to_string()));
    bridge().pick_image();
}

/// The photo picker's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Picked {
    /// The user went back without a picture.
    Cancelled,
    /// A picture the platform couldn't read (a format it can't decode, a broken file) or a picker that didn't open.
    Failed,
    /// The picture, scaled, as a JPEG.
    Jpeg(Vec<u8>),
}

/// The picker's answer for a list (`crate::picker` hands it on): the JPEG saved as Tını's picture of the list and
/// linked from its file; a picture that couldn't be read is told, a cancel isn't.
pub fn picked(answer: Picked) {
    use crate::picker::PickFor;
    let Some(PickFor::PlaylistCover(id)) = crate::picker::take(|w| matches!(w, PickFor::PlaylistCover(_))) else {
        return;
    };
    let jpeg = match answer {
        Picked::Cancelled => return,
        Picked::Failed => return tell(Refusal::Failed),
        Picked::Jpeg(jpeg) => jpeg,
    };
    let Some(file) = file_of(&id) else { return };
    // (nothing is saved for an edit that can't be made now)
    if lock(pending()).is_some() {
        return tell(Refusal::Failed);
    }
    if lock(refused()).contains(&id) || !get(&id).is_some_and(|p| p.editable) {
        return tell(Refusal::ReadOnly);
    }
    let b = bridge();
    let path = Places::now().own_picture(&file.name);
    // (a picture already there is the list's own, overwritten: it stays whatever happens)
    let fresh = b.read_image(&path).is_none();
    if !matches!(save_image(&path, &jpeg), Written::Done(_)) {
        return tell(Refusal::Failed);
    }
    match apply(&id, Op::Image(Some(path.clone())), false) {
        Ok(()) => {}
        Err(Refusal::Pending) => {
            if let Some(p) = lock(pending()).as_mut().filter(|p| p.id == id && fresh) {
                p.saved = Some(path);
            }
        }
        Err(r) => {
            if fresh {
                trash_image(&path);
            }
            tell(r);
        }
    }
}

/// Drops the list's picture line; Tını's own picture of it goes to the trash, another app's is left alone. A refusal
/// is the caller's to tell.
pub fn remove_cover(id: &str) -> Result<(), Refusal> {
    if !get(id).is_some_and(|p| p.editable) {
        return Err(Refusal::ReadOnly);
    }
    apply(id, Op::Image(None), false)
}
