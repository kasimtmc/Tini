//! The desktop's playlist files and their pictures: the lists in `<XDG Music>/Playlists` (`.m3u`, `.m3u8`, any case;
//! the folder made when the first one is saved), Tını's own pictures of them in `<XDG Pictures>/Tını/Listeler`. A
//! list's id is its file's absolute path; a picture's path a library path (the absolute one without its leading
//! `/`). Writes go through a temporary file and a rename (a list is never half written); renames never overwrite;
//! nothing is deleted: what goes goes to the freedesktop trash ([`trash`]), or stays if it can't. Every list is the
//! user's own here: no consent is asked. The photo picker is filekit's ([`pick_image`]), its picture scaled as the
//! covers are.

use super::{cover, xdg, xdg_base};
use crate::platform::{PlaylistFile, Written};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// `p` with its links resolved where it exists (the library's paths are canonical), else as it is.
fn canon(p: PathBuf) -> PathBuf {
    p.canonicalize().unwrap_or(p)
}

/// `<XDG Music>/Playlists` (whether it exists or not).
pub fn playlist_folder() -> PathBuf {
    canon(xdg::music_dir_root()).join("Playlists")
}

/// `<XDG Pictures>/Tını/Listeler` (whether it exists or not).
pub fn cover_folder() -> PathBuf {
    canon(xdg::pictures_dir_root()).join("Tını").join("Listeler")
}

/// A path as the library names it: absolute, without its leading `/`.
pub fn library_path(p: &Path) -> String {
    p.to_string_lossy().trim_start_matches('/').to_string()
}

/// A library path's file.
fn absolute(path: &str) -> PathBuf {
    PathBuf::from(format!("/{}", path.trim_start_matches('/')))
}

/// A name a file can have in one folder (no folder in it, not `.` or `..`).
fn plain_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\0'])
}

fn is_list_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    plain_name(name) && (lower.ends_with(".m3u") || lower.ends_with(".m3u8"))
}

/// The list file of `id`: one in the playlist folder, with a list's name.
fn list_file(id: &str) -> Option<PathBuf> {
    let p = PathBuf::from(id);
    let name = p.file_name()?.to_str()?;
    (is_list_name(name) && p.parent() == Some(playlist_folder().as_path())).then_some(p)
}

/// Tını's own picture at the library path `path`: one in the cover folder.
fn cover_file(path: &str) -> Option<PathBuf> {
    let p = absolute(path);
    let name = p.file_name()?.to_str()?;
    (plain_name(name) && p.parent() == Some(cover_folder().as_path())).then_some(p)
}

fn done(p: &Path) -> Written {
    Written::Done(p.to_string_lossy().into_owned())
}

/// `bytes` written whole at `file` (a file there replaced, its permissions kept; one behind a link written where it
/// is, the link kept): through a temporary file of this write's own beside it and a rename.
fn write_whole(file: &Path, bytes: &[u8]) -> bool {
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let real = std::fs::canonicalize(file).ok();
    let file = real.as_deref().unwrap_or(file);
    let (Some(dir), Some(name)) = (file.parent(), file.file_name()) else { return false };
    let n = WRITES.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".{}.{}-{n}.tini-tmp", name.to_string_lossy(), std::process::id()));
    let written = std::fs::write(&tmp, bytes).is_ok()
        && std::fs::metadata(file).map_or(true, |m| std::fs::set_permissions(&tmp, m.permissions()).is_ok())
        && std::fs::rename(&tmp, file).is_ok();
    if !written {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// `from` renamed `to`, never over a file there.
fn rename_new(from: &Path, to: &Path) -> bool {
    if from == to {
        return from.exists();
    }
    from.exists() && std::fs::symlink_metadata(to).is_err() && std::fs::rename(from, to).is_ok()
}

/// The playlist files, by name.
pub fn playlists() -> Vec<PlaylistFile> {
    let Ok(dir) = std::fs::read_dir(playlist_folder()) else { return Vec::new() };
    let mut files: Vec<PlaylistFile> = dir
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| {
            let name = e.file_name().into_string().ok().filter(|n| is_list_name(n))?;
            Some(PlaylistFile { id: e.path().to_string_lossy().into_owned(), name, own: true })
        })
        .collect();
    files.sort_by(|a, b| a.name.cmp(&b.name));
    files
}

pub fn read_playlist(id: &str) -> Option<Vec<u8>> {
    std::fs::read(list_file(id)?).ok()
}

/// `text` written into the list `id`, or (`None`) into a new list `name` (never over a file there).
pub fn write_playlist(id: Option<&str>, name: &str, text: &str) -> Written {
    match id {
        Some(id) => match list_file(id).filter(|f| f.is_file()) {
            Some(file) if write_whole(&file, text.as_bytes()) => done(&file),
            _ => Written::Failed,
        },
        None => {
            if !is_list_name(name) {
                return Written::Failed;
            }
            let dir = playlist_folder();
            let file = dir.join(name);
            let made = std::fs::create_dir_all(&dir).is_ok()
                && std::fs::OpenOptions::new().write(true).create_new(true).open(&file).is_ok();
            if made && write_whole(&file, text.as_bytes()) {
                done(&file)
            } else {
                if made {
                    let _ = std::fs::remove_file(&file);
                }
                Written::Failed
            }
        }
    }
}

pub fn rename_playlist(id: &str, name: &str) -> Written {
    let Some(from) = list_file(id) else { return Written::Failed };
    if !is_list_name(name) {
        return Written::Failed;
    }
    let to = playlist_folder().join(name);
    if rename_new(&from, &to) { done(&to) } else { Written::Failed }
}

pub fn trash_playlist(id: &str) -> Written {
    match list_file(id).filter(|f| f.is_file()) {
        Some(file) if trash(&file) => done(&file),
        _ => Written::Failed,
    }
}

/// A picture's bytes, wherever a list's line names it; none if it can't be read (or is empty).
pub fn read_image(path: &str) -> Option<Vec<u8>> {
    std::fs::read(absolute(path)).ok().filter(|b| !b.is_empty())
}

pub fn save_image(path: &str, jpeg: &[u8]) -> Written {
    let Some(file) = cover_file(path) else { return Written::Failed };
    let saved = file.parent().is_some_and(|d| std::fs::create_dir_all(d).is_ok()) && write_whole(&file, jpeg);
    if saved { Written::Done(path.to_string()) } else { Written::Failed }
}

pub fn rename_image(from: &str, to: &str) -> Written {
    match (cover_file(from), cover_file(to)) {
        (Some(a), Some(b)) if rename_new(&a, &b) => Written::Done(to.to_string()),
        _ => Written::Failed,
    }
}

pub fn trash_image(path: &str) -> Written {
    match cover_file(path).filter(|f| f.is_file()) {
        Some(file) if trash(&file) => Written::Done(path.to_string()),
        _ => Written::Failed,
    }
}

// ---- the trash ----------------------------------------------------------------------------------------------------

/// The user's trash (the freedesktop one): `$XDG_DATA_HOME/Trash`.
fn home_trash() -> PathBuf {
    xdg_base("XDG_DATA_HOME", ".local/share").join("Trash")
}

/// The file `file` (an absolute path) moved to the user's trash, its info beside it; false (the file left where it
/// is) if it can't be moved there: on another disk than the trash, it stays (never deleted).
pub fn trash(file: &Path) -> bool {
    trash_into(file, &home_trash(), SystemTime::now())
}

/// [`trash`] into the trash folder `trash`, deleted at `now`.
pub(crate) fn trash_into(file: &Path, trash: &Path, now: SystemTime) -> bool {
    let (files, info) = (trash.join("files"), trash.join("info"));
    if !make_private_dir(&files) || !make_private_dir(&info) {
        return false;
    }
    let Some(name) = file.file_name().and_then(|n| n.to_str()) else { return false };
    let Some(path) = file.to_str() else { return false };
    let text = format!("[Trash Info]\nPath={}\nDeletionDate={}\n", percent_encode(path), deletion_date(now));
    for n in 1..10_000 {
        let taken = trash_name(name, n);
        let info_file = info.join(format!("{taken}.trashinfo"));
        // (the info made first and alone: it claims the name)
        let claimed = std::fs::OpenOptions::new().write(true).create_new(true).open(&info_file);
        let mut claimed = match claimed {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return false,
        };
        let target = files.join(&taken);
        if std::fs::symlink_metadata(&target).is_ok() {
            // (a file left without its info: its name stays taken)
            let _ = std::fs::remove_file(&info_file);
            continue;
        }
        use std::io::Write;
        // (a rename only: across disks it fails, and the file stays where it is)
        let moved = claimed.write_all(text.as_bytes()).is_ok() && std::fs::rename(file, &target).is_ok();
        if !moved {
            let _ = std::fs::remove_file(&info_file);
        }
        return moved;
    }
    false
}

/// The `n`th name a file `name` takes in the trash: its own, then `Yol (2).m3u8`, `Yol (3).m3u8`…
fn trash_name(name: &str, n: u32) -> String {
    if n == 1 {
        return name.to_string();
    }
    match name.rfind('.').filter(|&i| i > 0) {
        Some(i) => format!("{} ({n}){}", &name[..i], &name[i..]),
        None => format!("{name} ({n})"),
    }
}

fn make_private_dir(dir: &Path) -> bool {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(dir).is_ok()
}

/// A path as the trash info's `Path` holds it: its bytes percent-encoded, but for the unreserved ones and `/`.
fn percent_encode(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for b in path.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// `now` as the trash info's `DeletionDate` holds it: the local time, `YYYY-MM-DDThh:mm:ss`.
fn deletion_date(now: SystemTime) -> String {
    let secs = now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    date_time(secs + local_offset(secs))
}

/// The seconds `secs` since 1970 as `YYYY-MM-DDThh:mm:ss`.
fn date_time(secs: i64) -> String {
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // (the civil date of a day count: Howard Hinnant's)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}", rest / 3600, rest % 3600 / 60, rest % 60)
}

/// The local time's offset from UTC at `secs`, in seconds.
#[cfg(target_os = "linux")]
fn local_offset(secs: i64) -> i64 {
    let t = secs as libc::time_t;
    // SAFETY: `localtime_r` writes only into the `tm` given, zeroed (a valid `tm`) beforehand.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() { 0 } else { tm.tm_gmtoff as i64 }
    }
}

#[cfg(not(target_os = "linux"))]
fn local_offset(_: i64) -> i64 {
    0
}

// ---- the photo picker ---------------------------------------------------------------------------------------------

/// A picker: what the dialog gave (a path, or the portal's `file://` address), none if closed without a choice; an
/// error if it couldn't be shown.
type ImagePicker = Arc<dyn Fn() -> Result<Option<String>, ()> + Send + Sync>;

/// A test's picker in place of the system's dialog ([`set_image_picker`]).
static IMAGE_PICKER: RwLock<Option<ImagePicker>> = RwLock::new(None);

/// Whether a picker is open (one at a time).
static PICKING: AtomicBool = AtomicBool::new(false);

/// What the open picker was asked for: its answer goes to it alone.
static OWNER: Mutex<Option<crate::picker::PickFor>> = Mutex::new(None);

/// The portal's name of the app's window, the picker's parent ([`set_parent_window`]); empty: none.
static PARENT: Mutex<String> = Mutex::new(String::new());

/// Makes `f` the photo picker (a test's: the system's dialog isn't shown), called off the UI thread; it gives a path
/// or a `file://` address, none for a cancel.
#[doc(hidden)]
pub fn set_image_picker(f: impl Fn() -> Option<String> + Send + Sync + 'static) {
    *IMAGE_PICKER.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(move || Ok(f())));
}

/// Whether the photo picker is open (or its answer still being made).
#[doc(hidden)]
pub fn image_picker_open() -> bool {
    PICKING.load(Ordering::SeqCst)
}

/// The window the photo picker shows over (the portal's `x11:…` or `wayland:…`; empty: none).
pub fn set_parent_window(window: String) {
    *PARENT.lock().unwrap_or_else(|e| e.into_inner()) = window;
}

/// Lets the next picker open once this one is done, even if it panicked.
struct Closed;

impl Drop for Closed {
    fn drop(&mut self) {
        PICKING.store(false, Ordering::SeqCst);
    }
}

/// Shows the photo picker, waited for on a thread of its own; the picture chosen, scaled to `crate::picker::side()`
/// pixels as a JPEG (what is transparent over white), is told to what the picker was asked for (through
/// `crate::picker::picked_for`), as a cancel and a picture that can't be read are. A second ask while it is open is
/// refused: the picker stays the first asker's (its owner put back), and its answer goes to it alone.
pub fn pick_image() {
    use crate::picker::Picked;
    let what = crate::picker::current();
    if PICKING.swap(true, Ordering::SeqCst) {
        if let Some(first) = OWNER.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            crate::picker::set(first);
        }
        return;
    }
    *OWNER.lock().unwrap_or_else(|e| e.into_inner()) = what.clone();
    let side = crate::picker::side();
    let picker = IMAGE_PICKER.read().unwrap_or_else(|e| e.into_inner()).clone();
    let picker = picker.unwrap_or_else(|| system_picker(PARENT.lock().unwrap_or_else(|e| e.into_inner()).clone()));
    let spawned = std::thread::Builder::new().name("tini-image-picker".into()).spawn(move || {
        let _closed = Closed;
        let answer = match picker() {
            Err(()) => Picked::Failed,
            Ok(None) => Picked::Cancelled,
            Ok(Some(picked)) => {
                let file = PathBuf::from(kompoz::filekit::PlatformFile::new(&picked).path());
                match std::fs::read(file).ok().and_then(|b| cover::scaled_jpeg(&b, side)) {
                    Some(jpeg) => Picked::Jpeg(jpeg),
                    None => Picked::Failed,
                }
            }
        };
        crate::picker::picked_for(what, answer);
    });
    if spawned.is_err() {
        PICKING.store(false, Ordering::SeqCst);
        crate::picker::picked(Picked::Failed);
    }
}

/// The system's photo picker over `parent`, opened in the XDG Pictures folder (if it is there).
#[cfg(target_os = "linux")]
fn system_picker(parent: String) -> ImagePicker {
    use kompoz::filekit::FileKitType;
    use kompoz::filekit::file_dialog::{FileDialogKind, FileDialogRequest};
    use kompoz::filekit::linux::{ChooserOptions, choose, default_title};
    let pictures = xdg::pictures_dir_root();
    let request = FileDialogRequest {
        kind: FileDialogKind::OpenFiles,
        r#type: FileKitType::Image,
        directory: if pictures.is_dir() { pictures.to_string_lossy().into_owned() } else { String::new() },
        ..FileDialogRequest::default()
    };
    let title = default_title(&request);
    Arc::new(move || {
        let result = choose(&ChooserOptions::from_env(), &parent, &title, &request);
        if result.error.is_some() {
            crate::platform::bridge().log("playlists: the photo picker couldn't be shown");
            return Err(());
        }
        Ok(result.files.into_iter().next())
    })
}

/// No photo picker here (the desktop's is Linux's in this version).
#[cfg(not(target_os = "linux"))]
fn system_picker(_parent: String) -> ImagePicker {
    Arc::new(|| Err(()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trash_info_dates_and_paths() {
        assert_eq!(date_time(0), "1970-01-01T00:00:00");
        assert_eq!(date_time(951_782_400 + 3_723), "2000-02-29T01:02:03");
        assert_eq!(date_time(1_798_329_600 + 86_399), "2026-12-27T23:59:59");
        assert_eq!(percent_encode("/home/k/Müzik/Gece Yolu.m3u8"), "/home/k/M%C3%BCzik/Gece%20Yolu.m3u8");
        assert_eq!(trash_name("Yol.m3u8", 1), "Yol.m3u8");
        assert_eq!(trash_name("Yol.m3u8", 2), "Yol (2).m3u8");
        assert_eq!(trash_name(".hidden", 3), ".hidden (3)");
    }

    /// A folder of one test.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tini-files-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
    #[test]
    fn a_file_on_another_disk_than_the_trash_stays() {
        // (a file on another file system than the trash: /dev/shm's memory one, where there is one apart)
        use std::os::unix::fs::MetadataExt;
        let trash = folder("other-disk").join("Trash");
        let shm = Path::new("/dev/shm");
        let apart = shm.is_dir()
            && std::fs::metadata(shm).map(|m| m.dev()).ok() != std::fs::metadata(trash.parent().unwrap()).map(|m| m.dev()).ok();
        if !apart {
            return;
        }
        let file = shm.join(format!("tini-files-test-{}.m3u8", std::process::id()));
        std::fs::write(&file, "#EXTM3U\n").unwrap();
        assert!(!trash_into(&file, &trash, SystemTime::now()));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "#EXTM3U\n");
        assert_eq!(std::fs::read_dir(trash.join("info")).unwrap().count(), 0);
        assert_eq!(std::fs::read_dir(trash.join("files")).unwrap().count(), 0);
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn a_name_left_in_the_trash_without_info_stays_taken() {
        let dir = folder("orphan");
        let trash = dir.join("Trash");
        std::fs::create_dir_all(trash.join("files")).unwrap();
        std::fs::write(trash.join("files/Yol.m3u8"), "old").unwrap();
        let file = dir.join("Yol.m3u8");
        std::fs::write(&file, "new").unwrap();
        assert!(trash_into(&file, &trash, UNIX_EPOCH));
        assert!(!file.exists());
        assert_eq!(std::fs::read_to_string(trash.join("files/Yol.m3u8")).unwrap(), "old");
        assert_eq!(std::fs::read_to_string(trash.join("files/Yol (2).m3u8")).unwrap(), "new");
        let info = std::fs::read_to_string(trash.join("info/Yol (2).m3u8.trashinfo")).unwrap();
        assert!(info.contains(&format!("Path={}\n", percent_encode(file.to_str().unwrap()))), "{info}");
        assert!(!trash.join("info/Yol.m3u8.trashinfo").exists());
    }

    #[test]
    fn writes_at_once_each_have_their_own_temporary_file() {
        let file = folder("at-once").join("Yol.m3u8");
        std::fs::write(&file, "x").unwrap();
        let threads: Vec<_> = (0..8)
            .map(|i| {
                let file = file.clone();
                std::thread::spawn(move || (0..100).all(|_| write_whole(&file, format!("{i}").as_bytes())))
            })
            .collect();
        assert!(threads.into_iter().all(|t| t.join().unwrap()));
        assert_eq!(std::fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_list_behind_a_link_is_written_where_it_is() {
        let dir = folder("link");
        let real = dir.join("real.m3u8");
        std::fs::write(&real, "old").unwrap();
        let link = dir.join("Yol.m3u8");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(write_whole(&link, b"new"));
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "new");
    }
}
