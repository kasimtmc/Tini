//! The desktop's music: the user's folders walked (sub-folders too, but hidden ones; each file once however the
//! folders overlap or symlinks lead, a symlink loop not followed), each music file's tags read through KompozR's audio tags unless the
//! index has it at the same size and time; and the [`Scanner`] the bridge asks, which answers with what it knows at
//! once and scans again in the background (on KompozR's workers), a newer scan cancelling a running one.

use super::index::{Entry, Index};
use kompoz::audio_tags::{AudioFormat, AudioTags};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use tini_library::Track;

pub use super::index::Tags;

/// The extensions scanned (lowercase); others are skipped.
const EXTENSIONS: [&str; 8] = ["flac", "mp3", "ogg", "oga", "opus", "wav", "m4a", "aac"];

/// A first scan shows what it found so far at most this often (a test's scanner may say otherwise).
const PROGRESS_EVERY: Duration = Duration::from_millis(700);

/// A file's tags through KompozR's audio tags; none if it can't be read as an audio file.
pub fn read_tags(path: &Path) -> Option<Tags> {
    let t = AudioTags::read(path).ok()?;
    let clean = |v: Option<String>| v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let mime = match t.format() {
        AudioFormat::OggOpus => "audio/opus",
        AudioFormat::OggVorbis => "audio/ogg",
        _ => "",
    };
    Some(Tags {
        title: clean(t.title()),
        artist: clean(t.artist()),
        album: clean(t.album()),
        album_artist: clean(t.album_artist()),
        track: t.track_number().unwrap_or(0),
        disc: t.disc_number().unwrap_or(0),
        year: t.year().and_then(|y| u32::try_from(y).ok()).unwrap_or(0),
        duration_ms: t.duration_ms().and_then(|d| u64::try_from(d).ok()).unwrap_or(0),
        mime: mime.to_string(),
        sample_rate: t.sample_rate().unwrap_or(0),
        bits_per_sample: t.bits_per_sample().unwrap_or(0),
        bitrate: t.bitrate().unwrap_or(0),
    })
}

/// The music files under `folders` as tracks (what is hidden under them skipped: a name starting with `.`). A file is
/// read (`read`) only if `index` doesn't have it at its size and modification time; what is read goes into the index,
/// and (a whole scan) the files no longer found leave it, but those of a folder that can't be reached now (a disk
/// unplugged): they wait for it, not shown, not read again when it is back.
/// `cancel` says yes: the scan stops, with no tracks (the index keeps what was read, and drops nothing).
pub fn scan(
    folders: &[PathBuf],
    index: &mut Index,
    read: &dyn Fn(&Path) -> Option<Tags>,
    cancel: &dyn Fn() -> bool,
) -> Vec<Track> {
    scan_found(folders, index, read, cancel, PROGRESS_EVERY, &mut |_, _| {}).map(|f| f.into_iter().map(|f| f.track).collect()).unwrap_or_default()
}

/// A track and the added folder it was found in.
#[derive(Clone, Debug, PartialEq)]
struct Found {
    root: PathBuf,
    track: Track,
}

/// [`scan`], telling `progress` what it found so far (and how many files it read) as it goes; `None` if cancelled.
fn scan_found(
    folders: &[PathBuf],
    index: &mut Index,
    read: &dyn Fn(&Path) -> Option<Tags>,
    cancel: &dyn Fn() -> bool,
    every: Duration,
    progress: &mut dyn FnMut(&[Found], usize),
) -> Option<Vec<Found>> {
    let mut dirs_seen: HashSet<PathBuf> = HashSet::new();
    let mut files_seen: HashSet<String> = HashSet::new();
    let mut found = Vec::new();
    let mut reads = 0usize;
    let mut told = Instant::now();
    let mut unreachable: HashSet<&Path> = HashSet::new();
    for root in folders {
        let Ok(top) = std::fs::canonicalize(root) else {
            unreachable.insert(root);
            continue;
        };
        let mut stack = vec![top];
        while let Some(dir) = stack.pop() {
            if cancel() {
                return None;
            }
            if !dirs_seen.insert(dir.clone()) {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            let mut children: Vec<PathBuf> =
                entries.flatten().filter(|e| !super::hidden(&e.file_name())).map(|e| e.path()).collect();
            children.sort();
            // (sub-folders after the files, in order)
            let mut subdirs = Vec::new();
            for child in children {
                // (a symlink followed to what it names; a broken one skipped)
                let Ok(meta) = std::fs::metadata(&child) else { continue };
                if meta.is_dir() {
                    if let Ok(c) = std::fs::canonicalize(&child) {
                        subdirs.push(c);
                    }
                    continue;
                }
                if !meta.is_file() || !is_music(&child) {
                    continue;
                }
                let Ok(canonical) = std::fs::canonicalize(&child) else { continue };
                let Some(key) = canonical.to_str().map(str::to_string) else { continue };
                if !files_seen.insert(key.clone()) {
                    continue;
                }
                let size = meta.len();
                let mtime_ns = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_nanos() as u64);
                let entry = match index.get(&key) {
                    Some(e) if e.size == size && e.mtime_ns == mtime_ns => {
                        let mut e = e.clone();
                        e.root = root.clone();
                        e
                    }
                    _ => {
                        if cancel() {
                            return None;
                        }
                        let tags = read(&canonical).unwrap_or_default();
                        reads += 1;
                        Entry { root: root.clone(), size, mtime_ns, tags }
                    }
                };
                found.push(Found { root: root.clone(), track: track_of(&key, &entry) });
                index.insert(key, entry);
                if cancel() {
                    return None;
                }
                if told.elapsed() >= every {
                    progress(&found, reads);
                    told = Instant::now();
                }
            }
            // (popped in order)
            stack.extend(subdirs.into_iter().rev());
        }
    }
    if cancel() {
        return None;
    }
    index.retain(|k, e| files_seen.contains(k) || unreachable.contains(e.root.as_path()));
    Some(found)
}

/// Whether `path` names a music file (by its extension).
pub(crate) fn is_music(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// The track of the file at `path` (canonical, absolute) as the index has it.
#[doc(hidden)]
pub fn track_of(path: &str, e: &Entry) -> Track {
    let name = path.rsplit_once('/').map_or(path, |(_, n)| n).to_string();
    let stem = name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s).to_string();
    let t = &e.tags;
    let folder = path.rsplit_once('/').map_or("", |(d, _)| d);
    let album_id = match &t.album {
        Some(album) => {
            let by = t.album_artist.as_deref().or(t.artist.as_deref()).unwrap_or("");
            stable_id(&format!("album\0{by}\0{album}"))
        }
        None => stable_id(&format!("folder\0{folder}")),
    };
    let mime = if t.mime.is_empty() { mime_of(&name).to_string() } else { t.mime.clone() };
    Track {
        id: stable_id(path),
        uri: uri_of(path),
        path: path.trim_start_matches('/').to_string(),
        name,
        mime,
        size: e.size,
        date_added: (e.mtime_ns / 1_000_000) as i64,
        title: t.title.clone().unwrap_or(stem),
        artist: t.artist.clone(),
        album: t.album.clone(),
        album_id,
        album_artist: t.album_artist.clone(),
        track: t.track,
        disc: t.disc,
        duration_ms: t.duration_ms,
        year: t.year,
        sample_rate: t.sample_rate,
        bits_per_sample: t.bits_per_sample,
        bitrate: t.bitrate,
        ..Track::default()
    }
}

fn mime_of(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "flac" => "audio/flac",
        "mp3" => "audio/mpeg",
        "ogg" | "oga" => "audio/ogg",
        "opus" => "audio/opus",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        _ => "",
    }
}

/// A stable, non-negative 63-bit id of `text` (FNV-1a; the same on every run and machine).
fn stable_id(text: &str) -> i64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    (h & i64::MAX as u64) as i64
}

/// `file://` and the path, percent-encoded ([`percent_encode`]).
pub fn uri_of(path: &str) -> String {
    format!("file://{}", percent_encode(path))
}

/// A path's bytes percent-encoded, but for the unreserved ones and `/` (a `file://` uri's, a trash info's `Path`).
pub fn percent_encode(path: &str) -> String {
    let mut out = String::with_capacity(path.len() + 16);
    for &b in path.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The path a `file://` uri names (percent-decoded); none for another uri.
pub fn path_of_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    if !rest.starts_with('/') {
        return None;
    }
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Some(PathBuf::from(String::from_utf8(out).ok()?))
}

// ---- the bridge's library ----

type Reader = Box<dyn Fn(&Path) -> Option<Tags> + Send + Sync>;
type Told = Box<dyn Fn() + Send + Sync>;

struct State {
    /// What the library is now, each track with the folder it was found in.
    found: Arc<Vec<Found>>,
    /// The folders asked last.
    folders: Vec<PathBuf>,
    /// The folders of the scan running now (its generation is [`Scanner::generation`]).
    running: Option<Vec<PathBuf>>,
    /// The folders of the last scan that ran to its end (asked again, they aren't walked again: a watch or a rescan
    /// says when they changed).
    scanned: Option<Vec<PathBuf>>,
    /// Files to read again on the next scan (a tags save).
    stale: HashSet<String>,
}

/// The desktop's library: the index loaded once, the folders scanned again on each ask in the background.
pub struct Scanner {
    path: PathBuf,
    read: Reader,
    told: Told,
    /// The index, held by the scan that runs (an older one lets it go once it sees it is cancelled).
    index: Mutex<Option<Index>>,
    state: Mutex<State>,
    idle: Condvar,
    /// One more for each scan started: a scan whose number is no longer this one is cancelled.
    generation: AtomicU64,
    /// Whether the index was read from disk.
    loaded: AtomicBool,
    /// How often a scan shows what it found so far, in nanoseconds.
    progress_every: AtomicU64,
}

impl Scanner {
    /// A library kept at `index` (read once, on the first ask), reading files with `read`, telling `told` when what
    /// it has changed.
    pub fn new(index: PathBuf, read: Reader, told: Told) -> Arc<Scanner> {
        Arc::new(Scanner {
            path: index,
            read,
            told,
            index: Mutex::new(None),
            state: Mutex::new(State {
                found: Arc::new(Vec::new()),
                folders: Vec::new(),
                running: None,
                scanned: None,
                stale: HashSet::new(),
            }),
            idle: Condvar::new(),
            generation: AtomicU64::new(0),
            loaded: AtomicBool::new(false),
            progress_every: AtomicU64::new(PROGRESS_EVERY.as_nanos() as u64),
        })
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The tracks of `folders` known now (the index's, on the first ask), at once; a scan of them starts in the
    /// background unless one of the same folders runs already (another one's is cancelled), or (none running) the
    /// last one was of them.
    pub fn query(self: &Arc<Self>, folders: &[PathBuf]) -> Vec<Track> {
        self.load();
        let mut st = self.state();
        st.folders = folders.to_vec();
        let current = match &st.running {
            Some(running) => running == folders,
            None => st.scanned.as_deref() == Some(folders),
        };
        if !current {
            self.start(&mut st);
        }
        st.found.iter().filter(|f| folders.contains(&f.root)).map(|f| f.track.clone()).collect()
    }

    /// The files at `paths` read again (a tags save), in a new scan of the folders asked last.
    pub fn rescan(self: &Arc<Self>, paths: &[PathBuf]) {
        self.load();
        let mut st = self.state();
        st.stale.extend(paths.iter().filter_map(|p| std::fs::canonicalize(p).ok()?.to_str().map(str::to_string)));
        self.start(&mut st);
    }

    /// A scan shows what it found so far at most this often (a test's: after each file).
    #[doc(hidden)]
    pub fn set_progress_every(&self, every: Duration) {
        self.progress_every.store(every.as_nanos() as u64, Ordering::SeqCst);
    }

    /// Every track it holds now, whatever the folders asked (a test's look inside).
    #[doc(hidden)]
    pub fn known(&self) -> Vec<Track> {
        self.state().found.iter().map(|f| f.track.clone()).collect()
    }

    /// How many scans were started (a test's look inside).
    #[doc(hidden)]
    pub fn scans(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    /// Whether a scan runs.
    pub fn is_scanning(&self) -> bool {
        self.state().running.is_some()
    }

    /// Waits until no scan runs.
    pub fn settle(&self) {
        let mut st = self.state();
        while st.running.is_some() {
            st = self.idle.wait(st).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// The index read from disk, once (no scan runs before the first ask: never waits on one).
    fn load(&self) {
        if self.loaded.load(Ordering::SeqCst) {
            return;
        }
        let mut ix = self.index.lock().unwrap_or_else(|e| e.into_inner());
        if ix.is_some() {
            return;
        }
        let index = Index::load(&self.path);
        // (a folder that can't be reached now shows nothing: its entries wait for it)
        let mut reachable: std::collections::HashMap<&Path, bool> = std::collections::HashMap::new();
        let mut found: Vec<Found> = index
            .iter()
            .filter(|(_, e)| *reachable.entry(e.root.as_path()).or_insert_with(|| e.root.is_dir()))
            .map(|(path, e)| Found { root: e.root.clone(), track: track_of(path, e) })
            .collect();
        found.sort_by(|a, b| a.track.path.cmp(&b.track.path));
        self.state().found = Arc::new(found);
        *ix = Some(index);
        self.loaded.store(true, Ordering::SeqCst);
    }

    /// A scan of the folders asked last, on one of KompozR's workers; the running one cancelled.
    fn start(self: &Arc<Self>, st: &mut State) {
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        st.running = Some(st.folders.clone());
        let me = self.clone();
        let folders = st.folders.clone();
        kompoz::coroutines::run_in_background(move || {
            let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| me.run(generation, &folders)));
            if run.is_err() {
                let mut st = me.state();
                if me.generation.load(Ordering::SeqCst) == generation {
                    st.running = None;
                    me.idle.notify_all();
                }
            }
        });
    }

    fn run(&self, generation: u64, folders: &[PathBuf]) {
        let current = || self.generation.load(Ordering::SeqCst) == generation;
        // (the running scan lets the index go once it sees it is cancelled; one cancelled meanwhile doesn't wait)
        let mut guard = loop {
            if !current() {
                return;
            }
            match self.index.try_lock() {
                Ok(g) => break g,
                Err(std::sync::TryLockError::Poisoned(e)) => break e.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(10)),
            }
        };
        let index = guard.get_or_insert_with(Index::default);
        let (before, stale) = {
            let mut st = self.state();
            (st.found.clone(), std::mem::take(&mut st.stale))
        };
        let mut dirty = false;
        for p in &stale {
            dirty |= index.remove(p).is_some();
        }
        let before_len = index.len();
        let cancel = || !current();
        let reads = AtomicUsize::new(0);
        let read = |p: &Path| {
            reads.fetch_add(1, Ordering::SeqCst);
            (self.read)(p)
        };
        let mut told_reads = 0;
        let mut progress = |sofar: &[Found], reads: usize| {
            if reads == told_reads {
                return;
            }
            told_reads = reads;
            // (what was found so far, and what was known of the rest)
            let ids: HashSet<i64> = sofar.iter().map(|f| f.track.id).collect();
            let mut shown = sofar.to_vec();
            shown.extend(before.iter().filter(|f| folders.contains(&f.root) && !ids.contains(&f.track.id)).cloned());
            {
                let mut st = self.state();
                if !current() {
                    return;
                }
                st.found = Arc::new(shown);
            }
            (self.told)();
        };
        let every = Duration::from_nanos(self.progress_every.load(Ordering::SeqCst));
        let result = scan_found(folders, index, &read, &cancel, every, &mut progress);
        let Some(mut found) = result else {
            // (cancelled: the stale files are read by the newer scan)
            let mut st = self.state();
            st.stale.extend(stale);
            return;
        };
        found.sort_by(|a, b| a.track.path.cmp(&b.track.path));
        dirty |= index.len() != before_len || reads.load(Ordering::SeqCst) > 0;
        let changed = {
            let mut st = self.state();
            if !current() {
                st.stale.extend(stale);
                return;
            }
            let changed = *st.found != found;
            st.found = Arc::new(found);
            st.running = None;
            st.scanned = Some(folders.to_vec());
            changed
        };
        if dirty || changed {
            let _ = index.save(&self.path);
        }
        drop(guard);
        self.idle.notify_all();
        if changed {
            (self.told)();
        }
    }
}
