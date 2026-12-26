//! A track's tags as Tını edits them, read and written through KompozR's audio tags over a file the platform opens:
//! the fields the editor shows, an edit that sets only what the user touched, what an album's files share, and the
//! editor's text rules. Platform-free: the files are opened, the consent asked and the rescan made through the
//! bridge.
//!
//! Saving: one consent for all the files of the save; then (on a worker: a file may be rewritten whole) each file
//! written in order on one of KompozR's workers (never a thread of its own: one attached to the JVM by a bridge call
//! must never end attached, ART aborts the app), stopping at the first that fails; the written files' albums' cached
//! covers forgotten and the files rescanned; for a minute after, on every read of the library, their old and current
//! albums' covers forgotten again (redrawn before the system's scan of each file, they were cached as they were; the
//! scan tells of each file apart, and other changes read the library too); a refusal or a failure told once.

use crate::picker::{PickFor, Picked};
use crate::platform::{TrackFile, bridge};
use crate::ui::shell::{Message, notify};
use kompoz::audio_tags::{AudioTags, Picture, PictureType, TagError};
use kompoz::prelude::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tini_library::Track;

/// The editable fields of one file, as read (none: the file has no such tag).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Fields {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub track: Option<u32>,
    pub track_total: Option<u32>,
    pub disc: Option<u32>,
    pub disc_total: Option<u32>,
    pub year: Option<i32>,
}

/// What the user changed: each field's outer `None` = untouched (never set, even to its own value), `Some(None)` =
/// removed, `Some(Some(v))` = set to `v`. The cover: a JPEG (already scaled, longest side at most 1000 px) as the
/// front cover, or the front cover removed.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Edit {
    pub title: Option<Option<String>>,
    pub artist: Option<Option<String>>,
    pub album: Option<Option<String>>,
    pub album_artist: Option<Option<String>>,
    pub genre: Option<Option<String>>,
    pub track: Option<Option<u32>>,
    pub track_total: Option<Option<u32>>,
    pub disc: Option<Option<u32>>,
    pub disc_total: Option<Option<u32>>,
    pub year: Option<Option<i32>>,
    pub cover: Option<Option<Vec<u8>>>,
}

/// What an album's files share (the album editor's fields): `Some(v)` where every file agrees (`Some(None)`: none
/// has it), `None` where they differ.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Shared {
    pub album: Option<Option<String>>,
    pub album_artist: Option<Option<String>>,
    pub genre: Option<Option<String>>,
    pub year: Option<Option<i32>>,
}

/// The file's editable fields and its front cover's bytes (else its first picture's).
pub fn read_fields(tags: &AudioTags) -> (Fields, Option<Vec<u8>>) {
    let fields = Fields {
        title: tags.title(),
        artist: tags.artist(),
        album: tags.album(),
        album_artist: tags.album_artist(),
        genre: tags.genre(),
        track: tags.track_number(),
        track_total: tags.track_total(),
        disc: tags.disc_number(),
        disc_total: tags.disc_total(),
        year: tags.year(),
    };
    (fields, tags.front_cover().map(|p| p.data))
}

/// The edit's touched fields set on the tags (the next save writes them); the others are left as read.
pub fn apply(tags: &mut AudioTags, edit: &Edit) {
    if let Some(v) = &edit.title {
        tags.set_title(v.clone());
    }
    if let Some(v) = &edit.artist {
        tags.set_artist(v.clone());
    }
    if let Some(v) = &edit.album {
        tags.set_album(v.clone());
    }
    if let Some(v) = &edit.album_artist {
        tags.set_album_artist(v.clone());
    }
    if let Some(v) = &edit.genre {
        tags.set_genre(v.clone());
    }
    if let Some(v) = edit.track {
        tags.set_track_number(v);
    }
    if let Some(v) = edit.track_total {
        tags.set_track_total(v);
    }
    if let Some(v) = edit.disc {
        tags.set_disc_number(v);
    }
    if let Some(v) = edit.disc_total {
        tags.set_disc_total(v);
    }
    if let Some(v) = edit.year {
        tags.set_year(v);
    }
    match &edit.cover {
        None => {}
        Some(Some(jpeg)) => tags.set_picture(Picture::front_cover(jpeg.clone())),
        Some(None) => tags.remove_pictures(PictureType::FrontCover),
    }
}

/// What every one of the files agrees on (no files: nothing shared).
pub fn shared(all: &[Fields]) -> Shared {
    fn agreed<T: Clone + PartialEq>(all: &[Fields], f: impl Fn(&Fields) -> &Option<T>) -> Option<Option<T>> {
        let first = f(all.first()?);
        all.iter().all(|x| f(x) == first).then(|| first.clone())
    }
    Shared {
        album: agreed(all, |f| &f.album),
        album_artist: agreed(all, |f| &f.album_artist),
        genre: agreed(all, |f| &f.genre),
        year: agreed(all, |f| &f.year),
    }
}

/// A track or disc number field's text: trimmed, empty = none, otherwise digits only and above zero (anything else
/// is refused at the field).
pub fn parse_number(text: &str) -> Result<Option<u32>, ()> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(());
    }
    match text.parse::<u32>() {
        Ok(0) | Err(_) => Err(()),
        Ok(n) => Ok(Some(n)),
    }
}

/// A text field's edit: trimmed; what it was (none counting as empty) = untouched, empty = removed.
pub fn text_edit(old: &Option<String>, typed: &str) -> Option<Option<String>> {
    let typed = typed.trim();
    if typed == old.as_deref().unwrap_or("").trim() {
        return None;
    }
    Some((!typed.is_empty()).then(|| typed.to_string()))
}

/// Whether the track's format is one whose tags Tını writes (FLAC, MP3, MP4/M4A, Ogg Vorbis/Opus, WAV, AIFF), by
/// its extension, else its MIME type: the lists' cheap check (opening the file decides).
pub fn may_edit(track: &Track) -> bool {
    let ext = track.name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    match ext.as_deref() {
        Some("flac" | "mp3" | "m4a" | "m4b" | "mp4" | "ogg" | "oga" | "opus" | "wav" | "aif" | "aiff" | "aifc") => true,
        Some(_) => false,
        None => matches!(
            track.mime.to_ascii_lowercase().as_str(),
            "audio/flac"
                | "audio/x-flac"
                | "audio/mpeg"
                | "audio/mp4"
                | "audio/x-m4a"
                | "audio/ogg"
                | "audio/opus"
                | "audio/vorbis"
                | "audio/wav"
                | "audio/x-wav"
                | "audio/aiff"
                | "audio/x-aiff"
        ),
    }
}

// ---- opening, consent, saving ----

/// What a tags edit has to tell the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagsMessage {
    /// The user refused the consent: nothing was written.
    Refused,
    /// A file couldn't be written (those before it were).
    Failed,
}

fn tell(m: TagsMessage) {
    notify(Message::Tags(m));
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the editor opens with: the tracks' fields, in their order, and the first one's cover.
#[derive(Clone, Debug, PartialEq)]
pub struct Opened {
    pub ids: Vec<i64>,
    pub fields: Vec<Fields>,
    pub cover: Option<Vec<u8>>,
}

/// The phone's own track `id` (another device's isn't editable).
fn local_track(id: i64) -> Option<Track> {
    crate::library::library().get(id).filter(|t| !tini_konrul::is_remote_uri(&t.uri)).cloned()
}

/// What is done with a file the platform opened: given its tags and, to save them, a way to write them back.
fn with_file<T>(
    file: TrackFile,
    f: impl FnOnce(AudioTags, &mut dyn FnMut(&mut AudioTags) -> Result<(), TagError>) -> Result<T, TagError>,
) -> Result<T, TagError> {
    match file {
        TrackFile::Path(path) => {
            let tags = AudioTags::read(&path)?;
            f(tags, &mut |t| t.save(&path).map(|_| ()))
        }
        #[cfg(unix)]
        TrackFile::Fd(fd) => {
            use std::os::fd::FromRawFd;
            if fd < 0 {
                return Err(TagError::Io("no descriptor".into()));
            }
            // SAFETY: the descriptor is the platform's, handed over: owned here, closed when `owned` drops (the
            // crate's reads and saves work on duplicates of it).
            let owned = unsafe { std::fs::File::from_raw_fd(fd) };
            let tags = AudioTags::read_fd(fd)?;
            let done = f(tags, &mut |t| t.save_fd(fd).map(|_| ()));
            drop(owned);
            done
        }
        #[cfg(not(unix))]
        TrackFile::Fd(_) => Err(TagError::Io("no file descriptors here".into())),
    }
}

/// The tracks' fields for the editor (and the first one's cover); `None` if any of them isn't the phone's, can't be
/// opened or read, or is in a format whose tags Tını doesn't write, or while a save is written (its files may be
/// half moved). A cover picked, or being picked, for an earlier editor is dropped, and so is a save whose consent
/// was never answered ([`CONSENT_WAIT`]). Reads every file: the app's editor calls [`open_in_background`].
pub fn open(ids: &[i64]) -> Option<Opened> {
    if !begin_open(ids) {
        return None;
    }
    read_opened(ids)
}

/// [`open`] with the files read on one of KompozR's workers; `done` is called there with what was opened (a panic
/// in the reading is `None`). What `open` drops before reading is dropped here at once.
pub fn open_in_background(ids: Vec<i64>, done: impl FnOnce(Option<Opened>) + Send + 'static) {
    if !begin_open(&ids) {
        return done(None);
    }
    kompoz::coroutines::run_in_background(move || {
        let opened = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read_opened(&ids))).ok().flatten();
        done(opened);
    });
}

/// What an open drops before reading (an earlier editor's cover, a stale save); whether it may read (some tracks,
/// no save being written: told as a failure).
fn begin_open(ids: &[i64]) -> bool {
    picked_state().set(None);
    crate::picker::take(|w| *w == PickFor::TrackCover);
    drop_stale_pending();
    if ids.is_empty() {
        return false;
    }
    if *lock(&busy().0) {
        tell(TagsMessage::Failed);
        return false;
    }
    true
}

/// The tracks' files read for the editor (see [`open`]).
fn read_opened(ids: &[i64]) -> Option<Opened> {
    let tracks: Vec<Track> = ids.iter().map(|&id| local_track(id)).collect::<Option<_>>()?;
    let b = bridge();
    let mut fields = Vec::with_capacity(tracks.len());
    let mut cover = None;
    for (i, t) in tracks.iter().enumerate() {
        let file = b.open_track(&t.uri, false)?;
        let (f, c) = with_file(file, |tags, _| Ok(read_fields(&tags))).ok()?;
        if i == 0 {
            cover = c;
        }
        fields.push(f);
    }
    Some(Opened { ids: ids.to_vec(), fields, cover })
}

/// A save waiting for the user's consent.
struct Pending {
    /// The tracks' ids, uris and album ids, in order.
    tracks: Vec<(i64, String, i64)>,
    edit: Edit,
    /// When the consent was asked.
    asked: Instant,
}

/// How long a consent asked may wait for its answer before a new save or editor lets it go (the user left the
/// dialog with its activity: no answer ever comes).
pub const CONSENT_WAIT: Duration = Duration::from_secs(120);

/// A save whose consent has waited longer than [`CONSENT_WAIT`] let go, silently.
fn drop_stale_pending() {
    let mut p = lock(pending());
    if p.as_ref().is_some_and(|p| now().duration_since(p.asked) >= CONSENT_WAIT) {
        *p = None;
    }
}

/// The consent couldn't be asked (the system's dialog didn't start): the save waiting for it is let go, nothing
/// written, and told as a failure (the user refused nothing).
pub fn consent_failed() {
    if lock(pending()).take().is_some() {
        tell(TagsMessage::Failed);
    }
}

/// The consent asked will never be answered (its dialog went with the activity): the save waiting for it is let
/// go, nothing written and nothing told.
pub fn consent_lost() {
    lock(pending()).take();
}

fn pending() -> &'static Mutex<Option<Pending>> {
    static PENDING: OnceLock<Mutex<Option<Pending>>> = OnceLock::new();
    PENDING.get_or_init(|| Mutex::new(None))
}

/// Whether a save is being written, and its end told.
fn busy() -> &'static (Mutex<bool>, Condvar) {
    static BUSY: OnceLock<(Mutex<bool>, Condvar)> = OnceLock::new();
    BUSY.get_or_init(|| (Mutex::new(false), Condvar::new()))
}

/// The busy flag, set while it lives and cleared when the save's work ends, however it ends (a work never run
/// included).
struct Busy;

impl Busy {
    fn new() -> Busy {
        *lock(&busy().0) = true;
        Busy
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        let (flag, ended) = busy();
        *lock(flag) = false;
        ended.notify_all();
    }
}

/// How long after a save the library's reads forget its covers.
const REFRESH_WINDOW: Duration = Duration::from_secs(60);

/// A save's written tracks (ids) and their albums before it, and when it was written.
struct Refresh {
    at: Instant,
    ids: Vec<i64>,
    albums: Vec<i64>,
}

/// Every save of the last [`REFRESH_WINDOW`], each with its own time.
fn to_refresh() -> &'static Mutex<Vec<Refresh>> {
    static REFRESH: OnceLock<Mutex<Vec<Refresh>>> = OnceLock::new();
    REFRESH.get_or_init(|| Mutex::new(Vec::new()))
}

/// A test's time ahead of the clock, in milliseconds ([`advance_clock`]).
static CLOCK_AHEAD: AtomicU64 = AtomicU64::new(0);

fn now() -> Instant {
    Instant::now() + Duration::from_millis(CLOCK_AHEAD.load(Ordering::Relaxed))
}

/// Moves the tags' clock ahead (a test's).
#[doc(hidden)]
pub fn advance_clock(by: Duration) {
    CLOCK_AHEAD.fetch_add(by.as_millis() as u64, Ordering::Relaxed);
}

/// The albums whose covers are forgotten now that `lib` was read: for every save of the last minute, its written
/// tracks' albums before it and in `lib` (whether or not the system's scan has reached them yet); a save a minute
/// old is let go. Called by the library on each read.
pub fn covers_to_forget(lib: &tini_library::Library) -> Vec<i64> {
    let mut r = lock(to_refresh());
    let at = now();
    r.retain(|refresh| at.duration_since(refresh.at) < REFRESH_WINDOW);
    let mut albums: Vec<i64> = Vec::new();
    for refresh in r.iter() {
        let current = refresh.ids.iter().filter_map(|&id| lib.get(id).map(|t| t.album_id));
        for a in refresh.albums.iter().copied().chain(current) {
            if !albums.contains(&a) {
                albums.push(a);
            }
        }
    }
    albums
}

/// Writes `edit` into the tracks' files once the user agrees (one consent for all of them). A track that isn't the
/// phone's, or a save while another one waits (for less than [`CONSENT_WAIT`]) or is written, is told as a failure.
pub fn save(ids: &[i64], edit: Edit) {
    let Some(tracks) =
        ids.iter().map(|&id| local_track(id).map(|t| (id, t.uri, t.album_id))).collect::<Option<Vec<_>>>()
    else {
        return tell(TagsMessage::Failed);
    };
    if tracks.is_empty() {
        return;
    }
    let uris: Vec<String> = tracks.iter().map(|(_, u, _)| u.clone()).collect();
    drop_stale_pending();
    {
        let busy = *lock(&busy().0);
        let mut p = lock(pending());
        if p.is_some() || busy {
            return tell(TagsMessage::Failed);
        }
        *p = Some(Pending { tracks, edit, asked: now() });
    }
    bridge().ask_tags_consent(&uris);
}

/// The edit waiting for the user's consent, if any (a test's).
#[doc(hidden)]
pub fn pending_edit() -> Option<Edit> {
    lock(pending()).as_ref().map(|p| p.edit.clone())
}

/// One file written: opened for writing, its tags read, the edit applied, saved.
fn write(uri: &str, edit: &Edit) -> Result<(), TagError> {
    let file = bridge().open_track(uri, true).ok_or_else(|| TagError::Io("not opened".into()))?;
    with_file(file, |mut tags, save| {
        apply(&mut tags, edit);
        save(&mut tags)
    })
}

/// The user's answer to the consent dialog. Refused: nothing is written, the user is told. Granted: the files are
/// written in order on a worker, up to the first that fails (or panics); what was written has its albums' covers
/// forgotten (and again after the library's next read) and is rescanned; a failure is told.
pub fn consented(granted: bool) {
    let Some(p) = lock(pending()).take() else { return };
    if !granted {
        return tell(TagsMessage::Refused);
    }
    let busy = Busy::new();
    kompoz::coroutines::run_in_background(move || {
        let _busy = busy;
        let mut written: Vec<(i64, String, i64)> = Vec::new();
        let finished = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for t in &p.tracks {
                if let Err(e) = write(&t.1, &p.edit) {
                    bridge().log(&format!("tags: a save failed ({})", kind(&e)));
                    return false;
                }
                written.push(t.clone());
            }
            true
        }));
        let failed = !matches!(finished, Ok(true));
        if finished.is_err() {
            bridge().log("tags: a save panicked");
        }
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if !written.is_empty() {
                let mut albums = Vec::new();
                for (_, _, a) in &written {
                    if !albums.contains(a) {
                        albums.push(*a);
                    }
                }
                let ids = written.iter().map(|(id, _, _)| *id).collect();
                lock(to_refresh()).push(Refresh { at: now(), ids, albums: albums.clone() });
                crate::library::forget_covers(&albums);
                bridge().rescan(&written.iter().map(|(_, u, _)| u.clone()).collect::<Vec<_>>());
            }
        }));
        if failed {
            tell(TagsMessage::Failed);
        }
    });
}

/// A save's error for the log: its kind only (an I/O error's words may name the file).
fn kind(e: &TagError) -> &'static str {
    match e {
        TagError::Io(_) => "io",
        _ => "tags",
    }
}

/// Waits for the save being written, if any (a test's).
#[doc(hidden)]
pub fn wait_saved() {
    let (flag, ended) = busy();
    let mut b = lock(flag);
    while *b {
        b = ended.wait(b).unwrap_or_else(|e| e.into_inner());
    }
}

// ---- the cover picked ----

fn picked_state() -> &'static MutableState<Option<Vec<u8>>> {
    static STATE: OnceLock<MutableState<Option<Vec<u8>>>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(None))
}

/// The cover picked for the open editor (a state: the editor follows it); none until one is picked.
pub fn picked_cover() -> Option<Vec<u8>> {
    picked_state().get()
}

/// Opens the system's photo picker for the open editor's cover.
pub fn choose_cover() {
    crate::picker::set(PickFor::TrackCover);
    bridge().pick_image();
}

/// The picker's answer for the editor (`crate::picker` hands it on): the JPEG kept as the picked cover; a picture
/// that couldn't be read is told, a cancel isn't.
pub fn picked(answer: Picked) {
    if crate::picker::take(|w| *w == PickFor::TrackCover).is_none() {
        return;
    }
    match answer {
        Picked::Cancelled => {}
        Picked::Failed => tell(TagsMessage::Failed),
        Picked::Jpeg(jpeg) => picked_state().set(Some(jpeg)),
    }
}
