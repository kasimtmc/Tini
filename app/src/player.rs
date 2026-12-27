//! The player: Tını's queue (tini-library's `Queue`) driving KompozR's `AudioPlayer`, one track at a time.
//!
//! Tını's queue owns the order, shuffle and repeat, so each track is opened on its own (`play_url`), not as a
//! KompozR playlist (`play_items`): near-gapless preloading is given up until true gapless comes (stage 21).
//!
//! The player lives on the UI thread, as KompozR's states do. It is driven by [`Player::tick`], which the UI calls
//! when the backend's state changes ([`PlayerTicker`]): it moves on at a track's end, and skips a track that fails.
//! Failures in a row are one *run*: the user is told once (a [`Notice`]), each failed track is tried once, and the
//! run stops at the queue's end or at a track that failed already (never looping over the same failures). A track
//! that has really played (2 s in) ends the run.
//!
//! An AAC file that fails is likely ALAC in an `.m4a` that MediaStore calls AAC: its id is kept in
//! `cache_dir()/unplayable.txt` (one id a line) and it is never queued again ([`Player::known_unplayable`]).
//!
//! The queue is kept in `data_dir()/queue.txt` on every track change and by [`Player::save`].
//!
//! Another device's tracks ([`Player::know`]) have negative ids and `konrul:` uris: the player finds a track in the
//! library, else among the remote tracks it knows. Such a track isn't opened at once: the player asks for its stream
//! URL ([`Player::pending_stream`]), which [`StreamResolver`] gets from Konrul's `files.stream` on a worker and hands
//! back ([`Player::stream_ready`]); only the latest request's answer counts. A URL that fails once opened (Konrul
//! restarted) is asked for again, once, before the track counts as failed. A track whose device can't be reached
//! fails as any other while it should play; paused (a restored queue), it stays current, and play asks again. The
//! remote tracks in the queue are kept with it, in `data_dir()/remote.txt` (one `RemoteTrack` row a line).

#![allow(non_snake_case)]

use crate::platform::{Shown, bridge};
use kompoz::audio_player::{AudioPlayer, AudioPlayerState};
use kompoz::media_engine::{AudioMode, CacheConfig};
use kompoz::prelude::*;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use tini_konrul::{RemoteTrack, is_remote_uri};
use tini_library::{Format, Library, Queue, Repeat, Track};

/// Within this of its duration, a track paused by the engine (not by the user) has ended.
const END_SLACK_MS: u64 = 250;
/// Played this far, a track has really played: a run of failures ends (a track failing on its first decodes,
/// after it reported playing, stays in the run).
const PLAYED_MS: u64 = 2_000;
/// Further in than this, "previous" starts the track over.
const RESTART_AFTER_MS: u64 = 3_000;
/// A remote track at its end this far past the last position seen playing was cut, not played out: the engine reads
/// a dead stream (Konrul restarted) as the end, at the duration at once.
const CUT_MS: u64 = 5_000;

/// What the backend is doing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum BackendState {
    /// Nothing open.
    #[default]
    Idle,
    /// Opening, or waiting for data.
    Buffering,
    Playing,
    Paused,
    /// The track played to its end.
    Ended,
    /// The track failed (to open, or while playing); the engine's message.
    Failed(String),
}

/// What plays the tracks: KompozR's `AudioPlayer` ([`KompozBackend`]), or a test's fake.
pub trait Backend {
    /// Opens `uri` and plays it from the start.
    fn open(&self, uri: &str);
    fn play(&self);
    fn pause(&self);
    /// Seeks; the media must be open (playing or paused).
    fn seek(&self, ms: u64);
    fn state(&self) -> BackendState;
    fn position_ms(&self) -> u64;
    /// 0 while unknown.
    fn duration_ms(&self) -> u64;
    /// The output gain, `0..=1` (not the system's volume). A backend without one ignores it.
    fn set_volume(&self, _volume: f32) {}
    /// The engine's playback state (what KompozR's spectrum listens to); none before the engine is made, and for a
    /// backend without one.
    fn playback(&self) -> Option<kompoz::media_engine::MediaPlaybackState> {
        None
    }
}

/// What the UI tells the user (as its own strings): data only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// A track failed and was skipped (once a run of failures).
    SkippedUnplayable { title: String },
    /// Nothing in what was asked to play can be played (the format's label, e.g. "ALAC").
    NotSupportedYet { format: &'static str },
}

/// A remote track's stream URL to ask Konrul for (`files.stream`), for the request `generation`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamRequest {
    pub generation: u64,
    pub device: String,
    pub path: String,
    /// Asked again after its stream died (Konrul restarted, maybe still reconnecting): an error is asked again for a
    /// while ([`StreamResolver`]) before the track is skipped.
    pub patient: bool,
}

/// The queue and the backend playing it. One per app ([`player`]); a test makes its own ([`Player::with_backend`]).
pub struct Player {
    backend: Box<dyn Backend>,
    /// The folders a test gave; none: the platform's, asked each time (Android's aren't there before `nativeInit`).
    dirs: Option<(PathBuf, PathBuf)>,
    /// The platform's cache folder, asked once it is ready (not a call to the platform each time).
    platform_cache: OnceCell<PathBuf>,
    inner: RefCell<Inner>,
    /// Bumped on every change: the UI reads it to follow the queue.
    revision: MutableState<u64>,
}

#[derive(Default)]
struct Inner {
    queue: Queue,
    lib: Arc<Library>,
    /// The user wants it playing (the play/pause button).
    want_playing: bool,
    /// The track the backend has open.
    loaded: Option<i64>,
    /// The open track's end or failure was acted on already.
    handled: bool,
    /// A seek waiting for the media to open (a restored position).
    pending_seek: Option<u64>,
    /// The tracks failed in the current run of failures (empty: no run).
    run: HashSet<i64>,
    notices: VecDeque<Notice>,
    /// `unplayable.txt`, read on first use.
    unplayable: Option<HashSet<i64>>,
    /// Each queue entry's key, in the queue's order: the same entry keeps it as the queue changes (a track queued
    /// twice is two entries), so the UI's rows keep theirs.
    entries: Vec<u64>,
    /// The last key given.
    last_entry: u64,
    /// The remote tracks the queue may hold, by id (with their library track).
    remote: HashMap<i64, (RemoteTrack, Track)>,
    /// The loaded track (a remote one) isn't open in the backend: its URL is being asked for, or couldn't be had.
    unopened: bool,
    /// The stream URL being asked for (the loaded track's).
    asking: Option<StreamRequest>,
    /// The last request's generation.
    generation: u64,
    /// The loaded remote track's URL was asked for again already (it went stale once).
    retried: bool,
    /// The open track's position last seen while it played (a failed stream's backend may say 0 after it failed).
    last_position: u64,
    /// The output gain, `0..=1` ([`Player::set_volume`]); `None`: never set, full.
    volume: Option<f32>,
    /// Another device's Tını plays this one ([`Player::lend`]): the queue isn't saved meanwhile, so the saved one
    /// stays this device's own.
    lent: bool,
}

impl Inner {
    /// Track `id`: the library's, else a known remote one.
    fn track(&self, id: i64) -> Option<&Track> {
        self.lib.get(id).or_else(|| self.remote.get(&id).map(|r| &r.1))
    }

    /// Whether `id` is a track the player can find.
    fn has(&self, id: i64) -> bool {
        self.track(id).is_some()
    }

    /// Asks for remote track `id`'s stream URL (a new generation); the track isn't open meanwhile.
    fn ask(&mut self, id: i64, patient: bool) -> bool {
        let Some((r, _)) = self.remote.get(&id) else { return false };
        let (device, path) = (r.device.clone(), r.path.clone());
        self.generation += 1;
        self.asking = Some(StreamRequest { generation: self.generation, device, path, patient });
        self.unopened = true;
        true
    }

    /// The entries' keys again after the queue's order changed from `old`: a track still there keeps a key it had
    /// (its first ones first), a new one gets a new key.
    fn rekey(&mut self, old: &[i64]) {
        let mut free: HashMap<i64, VecDeque<u64>> = HashMap::new();
        for (id, key) in old.iter().zip(&self.entries) {
            free.entry(*id).or_default().push_back(*key);
        }
        let mut last = self.last_entry;
        self.entries = self
            .queue
            .items()
            .iter()
            .map(|id| {
                free.get_mut(id).and_then(VecDeque::pop_front).unwrap_or_else(|| {
                    last += 1;
                    last
                })
            })
            .collect();
        self.last_entry = last;
    }
}

/// A seed for the shuffle, fresh each time it is turned on.
fn fresh_seed() -> u64 {
    static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    now ^ COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

impl Player {
    /// The app's player: KompozR's `AudioPlayer` (made on the first track), the app's folders, an empty library.
    pub fn new() -> Player {
        let mut p = Player::with_backend(Box::new(KompozBackend::new()), PathBuf::new(), PathBuf::new());
        p.dirs = None;
        p
    }

    pub fn with_backend(backend: Box<dyn Backend>, data_dir: PathBuf, cache_dir: PathBuf) -> Player {
        let dirs = Some((data_dir, cache_dir));
        Player { backend, dirs, platform_cache: OnceCell::new(), inner: RefCell::new(Inner::default()), revision: mutable_state_of(0) }
    }

    fn data_dir(&self) -> PathBuf {
        self.dirs.as_ref().map_or_else(|| bridge().data_dir(), |d| d.0.clone())
    }

    fn cache_dir(&self) -> PathBuf {
        if let Some(d) = &self.dirs {
            return d.1.clone();
        }
        if let Some(d) = self.platform_cache.get() {
            return d.clone();
        }
        let b = bridge();
        let dir = b.cache_dir();
        if b.is_ready() {
            let _ = self.platform_cache.set(dir.clone());
        }
        dir
    }

    fn bump(&self) {
        self.revision.set(self.revision.peek().wrapping_add(1));
    }

    /// Whether `id` can be queued: in the library, a playable format, not known to fail.
    fn queueable(&self) -> impl Fn(&i64) -> bool + use<> {
        let (lib, remote) = {
            let i = self.inner.borrow();
            let remote: HashMap<i64, bool> = i.remote.iter().map(|(id, (_, t))| (*id, t.playable())).collect();
            (i.lib.clone(), remote)
        };
        let bad = self.known_unplayable();
        move |id| match lib.get(*id) {
            Some(t) => t.playable() && !bad.contains(id),
            None => remote.get(id).copied().unwrap_or(false),
        }
    }

    /// Opens `id`, playing or paused, a seek waiting for it if any; kept as a track change. A remote track: its
    /// stream URL asked for (the track opened as it comes, [`stream_ready`](Player::stream_ready)).
    fn load(&self, id: i64, play: bool, seek: Option<u64>) {
        let Some(uri) = self.inner.borrow().track(id).map(|t| t.uri.clone()) else { return };
        if is_remote_uri(&uri) {
            if !self.inner.borrow_mut().ask(id, false) {
                return;
            }
            // (the track before it stops while the URL comes)
            if matches!(self.backend.state(), BackendState::Playing | BackendState::Buffering) {
                self.backend.pause();
            }
            self.inner.borrow_mut().retried = false;
        } else {
            self.backend.open(&uri);
            if !play {
                self.backend.pause();
            }
            let mut i = self.inner.borrow_mut();
            i.asking = None;
            i.unopened = false;
        }
        {
            let mut i = self.inner.borrow_mut();
            i.loaded = Some(id);
            i.handled = false;
            i.want_playing = play;
            i.pending_seek = seek;
            i.last_position = 0;
        }
        self.save();
        self.bump();
    }

    /// Stops where it is (the queue's end, or a run of failures).
    fn halt(&self) {
        self.backend.pause();
        {
            let mut i = self.inner.borrow_mut();
            i.want_playing = false;
            i.run.clear();
        }
        self.save();
        self.bump();
    }

    /// Opens the current track if it changed from the open one (none current: stops).
    fn follow_current(&self, play: bool) {
        let (current, loaded) = {
            let i = self.inner.borrow();
            (i.queue.current_id(), i.loaded)
        };
        if current == loaded {
            return;
        }
        match current {
            Some(id) => self.load(id, play, None),
            None => {
                self.inner.borrow_mut().loaded = None;
                self.halt();
            }
        }
    }

    /// Plays `ids` from `start`. Tracks that can't be played are left out (the start shifting with them); if none
    /// can, the queue stays as it was and a [`Notice::NotSupportedYet`] says so.
    pub fn play_list(&self, ids: Vec<i64>, start: usize) {
        self.list(ids, start, true);
    }

    /// [`Player::play_list`]'s queue, paused at its start (the music plays on another device, which is sent it).
    pub fn queue_list(&self, ids: Vec<i64>, start: usize) {
        self.list(ids, start, false);
    }

    fn list(&self, ids: Vec<i64>, start: usize, play: bool) {
        let ok = self.queueable();
        let kept: Vec<i64> = ids.iter().copied().filter(|id| ok(id)).collect();
        if kept.is_empty() {
            let mut i = self.inner.borrow_mut();
            let format = ids.get(start).and_then(|id| i.track(*id)).map_or(Format::Other, Track::format);
            i.notices.push_back(Notice::NotSupportedYet { format: format.label() });
            return;
        }
        let at = ids[..start.min(ids.len())].iter().filter(|id| ok(id)).count().min(kept.len() - 1);
        let id = {
            let mut i = self.inner.borrow_mut();
            let old = i.queue.items().to_vec();
            let shuffled = i.queue.shuffle();
            if shuffled {
                i.queue.set_shuffle(false, 0);
            }
            i.queue.replace(kept, at);
            if shuffled {
                i.queue.set_shuffle(true, fresh_seed());
            }
            i.rekey(&old);
            i.run.clear();
            i.queue.current_id()
        };
        if let Some(id) = id {
            self.load(id, play, None);
        }
    }

    /// Queues `ids` after the current track (playing them if nothing is current).
    pub fn play_next(&self, ids: &[i64]) {
        self.insert(ids, true);
    }

    /// Queues `ids` at the end (playing them if nothing is current).
    pub fn add(&self, ids: &[i64]) {
        self.insert(ids, false);
    }

    fn insert(&self, ids: &[i64], next: bool) {
        let ok = self.queueable();
        let ids: Vec<i64> = ids.iter().copied().filter(|id| ok(id)).collect();
        if ids.is_empty() {
            return;
        }
        let start = {
            let mut i = self.inner.borrow_mut();
            let old = i.queue.items().to_vec();
            if next {
                i.queue.play_next(&ids);
            } else {
                i.queue.add(&ids);
            }
            i.rekey(&old);
            if i.queue.current().is_none() {
                let at = if next { 0 } else { i.queue.items().len() - ids.len() };
                i.queue.jump(at)
            } else {
                None
            }
        };
        match start {
            Some(id) => self.load(id, true, None),
            None => {
                self.save();
                self.bump();
            }
        }
    }

    pub fn toggle(&self) {
        let (playing, current, loaded, seek) = {
            let i = self.inner.borrow();
            (i.want_playing, i.queue.current_id(), i.loaded, i.pending_seek)
        };
        if playing {
            self.backend.pause();
            self.inner.borrow_mut().want_playing = false;
            self.save();
            self.bump();
            return;
        }
        let Some(id) = current else { return };
        let (asking, unopened) = {
            let i = self.inner.borrow();
            (i.asking.is_some(), i.unopened)
        };
        if asking && loaded == Some(id) {
            // (its URL is coming: it opens playing)
            self.inner.borrow_mut().want_playing = true;
            self.bump();
            return;
        }
        let broken = matches!(self.backend.state(), BackendState::Idle | BackendState::Failed(_));
        if loaded != Some(id) || broken || unopened {
            // (nothing open yet: restored before the library came, or a device that couldn't be reached; or it
            // failed: tried again)
            self.load(id, true, seek);
            return;
        }
        self.backend.play();
        {
            let mut i = self.inner.borrow_mut();
            i.want_playing = true;
            i.handled = false;
        }
        self.bump();
    }

    /// The next track, playing or paused as now ("repeat one" too goes on to the next).
    pub fn next(&self) {
        let (id, play) = {
            let mut i = self.inner.borrow_mut();
            let r = i.queue.repeat();
            if r == Repeat::One {
                i.queue.set_repeat(Repeat::Off);
            }
            let id = i.queue.advance();
            i.queue.set_repeat(r);
            i.run.clear();
            (id, i.want_playing)
        };
        if let Some(id) = id {
            self.load(id, play, None);
        }
    }

    /// The previous track; more than 3 s in, the current one from its start.
    pub fn previous(&self) {
        if self.position_ms() > RESTART_AFTER_MS {
            self.seek(0);
            return;
        }
        let (before, after, play) = {
            let mut i = self.inner.borrow_mut();
            let before = i.queue.current_id();
            let after = i.queue.back();
            i.run.clear();
            (before, after, i.want_playing)
        };
        match after {
            Some(id) if after != before => self.load(id, play, None),
            _ => self.seek(0),
        }
    }

    pub fn seek(&self, ms: u64) {
        let unopened = self.inner.borrow().unopened;
        let ready = !unopened && matches!(self.backend.state(), BackendState::Playing | BackendState::Paused | BackendState::Ended);
        if ready {
            self.backend.seek(ms);
        }
        {
            let mut i = self.inner.borrow_mut();
            i.pending_seek = (!ready).then_some(ms);
            // (a drag to the end is an end, not a cut)
            if ready {
                i.last_position = ms;
            }
            // (only a seek applied leaves the end or failure acted on: a failed track's seek does nothing)
            if ready {
                i.handled = false;
            }
        }
        self.bump();
    }

    pub fn jump(&self, index: usize) {
        let id = {
            let mut i = self.inner.borrow_mut();
            i.run.clear();
            i.queue.jump(index)
        };
        if let Some(id) = id {
            self.load(id, true, None);
        }
    }

    pub fn move_item(&self, from: usize, to: usize) {
        {
            let mut i = self.inner.borrow_mut();
            let len = i.queue.items().len();
            i.queue.move_item(from, to);
            // (the entry moves with its track)
            if from < len && to < len && i.entries.len() == len {
                let key = i.entries.remove(from);
                i.entries.insert(to, key);
            }
        }
        self.save();
        self.bump();
    }

    /// Removing the current track plays the next one (or stops at the end).
    pub fn remove(&self, index: usize) {
        let play = {
            let mut i = self.inner.borrow_mut();
            let len = i.queue.items().len();
            i.queue.remove(index);
            // (that entry's key goes, not another copy's of the same track)
            if index < len && i.entries.len() == len {
                i.entries.remove(index);
            }
            i.want_playing
        };
        self.follow_current(play);
        self.save();
        self.bump();
    }

    pub fn set_shuffle(&self, on: bool) {
        {
            let mut i = self.inner.borrow_mut();
            let old = i.queue.items().to_vec();
            i.queue.set_shuffle(on, fresh_seed());
            i.rekey(&old);
        }
        self.save();
        self.bump();
    }

    pub fn set_repeat(&self, r: Repeat) {
        self.inner.borrow_mut().queue.set_repeat(r);
        self.save();
        self.bump();
    }

    pub fn shuffle(&self) -> bool {
        self.revision.get();
        self.inner.borrow().queue.shuffle()
    }

    pub fn repeat(&self) -> Repeat {
        self.revision.get();
        self.inner.borrow().queue.repeat()
    }

    pub fn current(&self) -> Option<Track> {
        self.revision.get();
        let i = self.inner.borrow();
        i.queue.current_id().and_then(|id| i.track(id)).cloned()
    }

    /// Track `id` as the player knows it: the library's, else a remote one it was told of ([`Player::know`]).
    pub fn track(&self, id: i64) -> Option<Track> {
        self.revision.get();
        self.inner.borrow().track(id).cloned()
    }

    /// The current track's device (its Konrul id), when it is another device's.
    pub fn current_device(&self) -> Option<String> {
        self.revision.get();
        let i = self.inner.borrow();
        i.queue.current_id().and_then(|id| i.remote.get(&id)).map(|(r, _)| r.device.clone())
    }

    /// What Konrul's fling may take from this phone: the current track, if it is a local one (another device's, or no
    /// queue at all: nothing).
    pub fn shown(&self) -> Option<Shown> {
        self.revision.get();
        let i = self.inner.borrow();
        let id = i.queue.current_id().filter(|id| !i.remote.contains_key(id))?;
        i.track(id).map(|t| Shown { uri: t.uri.clone(), mime: t.mime.clone(), name: t.name.clone() })
    }

    /// Remote track `id` as the player was told of it ([`Player::know`]): its device and that device's own path.
    pub fn remote_track(&self, id: i64) -> Option<RemoteTrack> {
        self.inner.borrow().remote.get(&id).map(|(r, _)| r.clone())
    }

    /// Makes queue entry `index` current at `position_ms`, playing or paused: the music taken back from another
    /// device's Tını, where it was there. Nothing for an index outside the queue.
    pub fn resume_at(&self, index: usize, position_ms: u64, play: bool) {
        let id = {
            let mut i = self.inner.borrow_mut();
            i.run.clear();
            i.queue.jump(index)
        };
        if let Some(id) = id {
            self.load(id, play, (position_ms > 0).then_some(position_ms));
        }
    }

    /// Remote tracks the queue may hold (another device's, before they are played or queued).
    pub fn know(&self, tracks: Vec<RemoteTrack>) {
        let mut i = self.inner.borrow_mut();
        for r in tracks {
            let t = r.to_track();
            i.remote.insert(t.id, (r, t));
        }
    }

    /// The engine's playback state, for KompozR's spectrum (a state: what reads it follows the engine being made).
    pub fn playback(&self) -> Option<kompoz::media_engine::MediaPlaybackState> {
        self.revision.get();
        self.backend.playback()
    }

    /// The stream URL [`StreamResolver`] has to ask for, if any (a state: what reads it follows the player).
    pub fn pending_stream(&self) -> Option<StreamRequest> {
        self.revision.get();
        self.inner.borrow().asking.clone()
    }

    /// The answer to the stream request `generation` (on the UI thread): its URL opened, or (an error code) the
    /// track failed: skipped while it should play, else left current and unopened (play asks again). An answer to
    /// an older request is ignored.
    pub fn stream_ready(&self, generation: u64, result: Result<String, String>) {
        let want = {
            let mut i = self.inner.borrow_mut();
            if i.asking.as_ref().is_none_or(|r| r.generation != generation) {
                return;
            }
            i.asking = None;
            i.want_playing
        };
        match result {
            Ok(url) => {
                self.backend.open(&url);
                if !want {
                    self.backend.pause();
                }
                let mut i = self.inner.borrow_mut();
                i.unopened = false;
                i.handled = false;
            }
            Err(_) if want => {
                self.inner.borrow_mut().handled = true;
                self.skip_failed();
            }
            Err(_) => {}
        }
        self.bump();
    }

    pub fn queue_ids(&self) -> Vec<i64> {
        self.revision.get();
        self.inner.borrow().queue.items().to_vec()
    }

    /// Each queue entry's key, in the queue's order ([`queue_ids`](Player::queue_ids)'s): kept by an entry while
    /// the queue changes around it, two copies of a track told apart.
    pub fn queue_keys(&self) -> Vec<u64> {
        self.revision.get();
        self.inner.borrow().entries.clone()
    }

    pub fn current_index(&self) -> Option<usize> {
        self.revision.get();
        self.inner.borrow().queue.current()
    }

    /// One more on every change of the queue or of what plays (a state: what reads it follows the player).
    pub fn revision(&self) -> u64 {
        self.revision.get()
    }

    /// Whether there is a queue at all (the player's UI shows then).
    pub fn has_queue(&self) -> bool {
        self.revision.get();
        !self.inner.borrow().queue.items().is_empty()
    }

    /// Whether it plays (or the user asked it to, and it is opening).
    pub fn is_playing(&self) -> bool {
        self.revision.get();
        self.inner.borrow().want_playing
    }

    pub fn position_ms(&self) -> u64 {
        let (pending, unopened) = {
            let i = self.inner.borrow();
            (i.pending_seek, i.unopened)
        };
        // (a remote track not open yet: the backend's is the track's before it)
        match unopened {
            true => pending.unwrap_or(0),
            false => pending.unwrap_or_else(|| self.backend.position_ms()),
        }
    }

    /// The backend's, else the library's (before the media opened).
    pub fn duration_ms(&self) -> u64 {
        if self.inner.borrow().unopened {
            return self.current().map_or(0, |t| t.duration_ms);
        }
        match self.backend.duration_ms() {
            0 => self.current().map_or(0, |t| t.duration_ms),
            d => d,
        }
    }

    /// Sets the output gain (clamped to `0..=1`; not the system's volume): another device's Tını controlling this
    /// one turns it. Not kept across runs.
    pub fn set_volume(&self, volume: f32) {
        let v = if volume.is_finite() { volume.clamp(0.0, 1.0) } else { 1.0 };
        self.backend.set_volume(v);
        self.inner.borrow_mut().volume = Some(v);
        self.bump();
    }

    /// The output gain, `0..=1` (1 until it is set).
    pub fn volume(&self) -> f32 {
        self.revision.get();
        self.inner.borrow().volume.unwrap_or(1.0)
    }

    /// The next thing to tell the user, once.
    pub fn take_notice(&self) -> Option<Notice> {
        self.inner.borrow_mut().notices.pop_front()
    }

    /// The tracks known to fail (AAC files that are really ALAC): greyed out, never queued.
    pub fn known_unplayable(&self) -> HashSet<i64> {
        let mut i = self.inner.borrow_mut();
        i.unplayable
            .get_or_insert_with(|| {
                let text = std::fs::read_to_string(self.cache_dir().join("unplayable.txt")).unwrap_or_default();
                text.lines().filter_map(|l| l.trim().parse().ok()).collect()
            })
            .clone()
    }

    fn remember_unplayable(&self, id: i64) {
        if self.known_unplayable().contains(&id) {
            return;
        }
        if let Some(set) = self.inner.borrow_mut().unplayable.as_mut() {
            set.insert(id);
        }
        let dir = self.cache_dir();
        let _ = std::fs::create_dir_all(&dir);
        let file = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("unplayable.txt"));
        if let Ok(mut f) = file {
            let _ = writeln!(f, "{id}");
        }
    }

    /// The library changed: tracks no longer in it leave the queue (a removed current one: the next plays). Known
    /// remote tracks stay.
    pub fn library_reloaded(&self, lib: Arc<Library>) {
        let (play, restored_seek) = {
            let mut i = self.inner.borrow_mut();
            let before = i.queue.current_id();
            let old = i.queue.items().to_vec();
            let remote: HashSet<i64> = i.remote.keys().copied().collect();
            i.queue.retain(|id| lib.get(id).is_some() || remote.contains(&id));
            i.rekey(&old);
            i.lib = lib;
            // (the same current track never opened: a queue restored before the library came, opened paused)
            let restored = before.is_some() && before == i.queue.current_id() && i.loaded.is_none();
            (i.want_playing, if restored { i.pending_seek } else { None })
        };
        let (current, loaded) = {
            let i = self.inner.borrow();
            (i.queue.current_id(), i.loaded)
        };
        match (current, loaded) {
            (Some(id), None) => self.load(id, play, restored_seek),
            _ => self.follow_current(play),
        }
        self.bump();
    }

    /// Lends the player to another device's Tını: its own queue saved now, and not overwritten by what that one
    /// plays until [`end_lending`](Player::end_lending).
    pub fn lend(&self) {
        if self.inner.borrow().lent {
            return;
        }
        self.save();
        self.inner.borrow_mut().lent = true;
    }

    /// Whether the player is lent ([`lend`](Player::lend)).
    pub fn is_lent(&self) -> bool {
        self.inner.borrow().lent
    }

    /// The player back from another device's Tını, what it has now kept as its own (this device hands it on to
    /// another one): saved from now on, as a queue of its own.
    pub fn keep_lent(&self) {
        if !std::mem::replace(&mut self.inner.borrow_mut().lent, false) {
            return;
        }
        self.save();
    }

    /// The player back from another device's Tını: its own saved queue again, paused at its position (none saved:
    /// an empty queue, stopped).
    pub fn end_lending(&self) {
        if !std::mem::replace(&mut self.inner.borrow_mut().lent, false) {
            return;
        }
        self.backend.pause();
        let saved = std::fs::read_to_string(self.data_dir().join("queue.txt")).unwrap_or_default();
        if Queue::from_text(&saved).is_some() {
            self.restore();
            return;
        }
        {
            let mut i = self.inner.borrow_mut();
            let old = i.queue.items().to_vec();
            i.queue = Queue::default();
            i.rekey(&old);
            i.loaded = None;
            i.asking = None;
            i.unopened = false;
            i.pending_seek = None;
        }
        self.halt();
    }

    /// Keeps the queue and the position in `data_dir()/queue.txt`, its remote tracks in `data_dir()/remote.txt`
    /// (not while the player is lent: the saved queue stays this device's own).
    pub fn save(&self) {
        if self.inner.borrow().lent {
            return;
        }
        let position = self.position_ms();
        let (text, rows) = {
            let i = self.inner.borrow();
            let mut seen = HashSet::new();
            let rows: String = i
                .queue
                .items()
                .iter()
                .filter(|id| seen.insert(**id))
                .filter_map(|id| i.remote.get(id))
                .map(|(r, _)| r.to_row() + "\n")
                .collect();
            (i.queue.to_text(position), rows)
        };
        let dir = self.data_dir();
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("queue.txt"), text);
        let _ = std::fs::write(dir.join("remote.txt"), rows);
    }

    /// The saved queue back, paused at its position, without the tracks no longer in the library (its remote
    /// tracks, from `remote.txt`, stay).
    pub fn restore(&self) {
        let dir = self.data_dir();
        let rows = std::fs::read_to_string(dir.join("remote.txt")).unwrap_or_default();
        self.know(rows.lines().filter_map(RemoteTrack::from_row).collect());
        let text = std::fs::read_to_string(dir.join("queue.txt")).unwrap_or_default();
        let Some((queue, position)) = Queue::from_text(&text) else { return };
        let id = {
            let mut i = self.inner.borrow_mut();
            i.queue = queue;
            // (tracks deleted since it was saved leave it; a deleted current one: the next is current, at its start)
            let saved = i.queue.current_id();
            let known: HashSet<i64> = i.queue.items().iter().copied().filter(|id| i.has(*id)).collect();
            i.queue.retain(|id| known.contains(&id));
            i.rekey(&[]);
            i.want_playing = false;
            i.loaded = None;
            i.run.clear();
            let same = saved.is_some() && saved == i.queue.current_id();
            i.pending_seek = (same && position > 0).then_some(position);
            i.queue.current_id().filter(|id| i.has(*id))
        };
        match id {
            Some(id) => {
                let seek = self.inner.borrow().pending_seek;
                self.load(id, false, seek);
            }
            None => self.bump(),
        }
    }

    /// Acts on the backend's state: a waiting seek once the media is open, the next track at an end, a skip on a
    /// failure. The UI calls it when that state changes ([`PlayerTicker`]); calling it more often is harmless.
    pub fn tick(&self) {
        let state = self.backend.state();
        let (handled, want, pending) = {
            let i = self.inner.borrow();
            // (a remote track not open yet: the backend's state is the track's before it)
            if i.loaded.is_none() || i.unopened {
                return;
            }
            (i.handled, i.want_playing, i.pending_seek)
        };
        if state == BackendState::Playing && pending.is_none() {
            let position = self.backend.position_ms();
            if position > 0 {
                self.inner.borrow_mut().last_position = position;
            }
        }
        match &state {
            BackendState::Playing | BackendState::Paused => {
                if let Some(ms) = pending {
                    self.backend.seek(ms);
                    self.inner.borrow_mut().pending_seek = None;
                    return;
                }
            }
            _ => {}
        }
        if handled {
            return;
        }
        match state {
            BackendState::Playing => {
                if self.backend.position_ms() >= PLAYED_MS {
                    self.inner.borrow_mut().run.clear();
                }
            }
            BackendState::Failed(why) => {
                if self.ask_again(None) {
                    return;
                }
                // (the engine's message with any address in it masked, and nothing else of the track)
                let remote = self.current().is_some_and(|t| is_remote_uri(&t.uri));
                let why: String = why
                    .split_whitespace()
                    .map(|w| if w.contains("://") || w.contains('/') { "<…>" } else { w })
                    .collect::<Vec<_>>()
                    .join(" ");
                bridge().log(&format!("player: a track failed to play (remote={remote}): {why}"));
                self.inner.borrow_mut().handled = true;
                self.skip_failed();
            }
            // (an end reported late, for the previous track, finds the new one far from its end: ignored)
            BackendState::Ended if self.at_end() => self.end_or_cut(),
            BackendState::Paused if want && self.at_end() => self.end_or_cut(),
            BackendState::Ended | BackendState::Paused => {}
            BackendState::Idle | BackendState::Buffering => {}
        }
    }

    /// The open track at its end: the next one; but a remote track that jumped there from far before it was cut
    /// ([`CUT_MS`]): asked again, to carry on where it was cut.
    fn end_or_cut(&self) {
        let cut_at = {
            let i = self.inner.borrow();
            let remote = i.loaded.is_some_and(|id| i.remote.contains_key(&id));
            (remote && i.last_position + CUT_MS < self.backend.duration_ms()).then_some(i.last_position)
        };
        if cut_at.is_some() && self.ask_again(cut_at) {
            return;
        }
        self.inner.borrow_mut().handled = true;
        self.ended();
    }

    /// A remote track's URL failing for the first time since it loaded (Konrul restarted: its URLs died): asked for
    /// again, to carry on where it was (at `cut_at` when given). False if it isn't remote or was asked again already.
    fn ask_again(&self, cut_at: Option<u64>) -> bool {
        let now = self.backend.position_ms();
        {
            let mut i = self.inner.borrow_mut();
            // (a backend that failed may say 0: the last position seen playing, then)
            let position = cut_at.unwrap_or(if now > 0 { now } else { i.last_position });
            let Some(id) = i.loaded else { return false };
            if i.retried || !i.remote.contains_key(&id) || !i.ask(id, true) {
                return false;
            }
            i.retried = true;
            if i.pending_seek.is_none() && position > 0 {
                i.pending_seek = Some(position);
            }
        }
        self.bump();
        true
    }

    /// Whether the open track's position is at its end.
    fn at_end(&self) -> bool {
        let duration = self.backend.duration_ms();
        duration > 0 && self.backend.position_ms() + END_SLACK_MS >= duration
    }

    fn ended(&self) {
        // (a track that played to its end has really played: a run of failures is over)
        let next = {
            let mut i = self.inner.borrow_mut();
            i.run.clear();
            i.queue.advance()
        };
        match next {
            Some(id) => self.load(id, true, None),
            None => self.halt(),
        }
    }

    fn skip_failed(&self) {
        let failed = {
            let i = self.inner.borrow();
            i.loaded.and_then(|id| i.track(id)).cloned()
        };
        let Some(failed) = failed else { return self.halt() };
        // (only the phone's own AAC files: another device's are read by Konrul, whatever MediaStore says)
        if failed.id > 0 && failed.format() == Format::Aac {
            self.remember_unplayable(failed.id);
        }
        // (playing or paused as it was: a restored queue's track failing to open stays paused on the next one)
        let (next, play) = {
            let mut i = self.inner.borrow_mut();
            if i.run.is_empty() {
                i.notices.push_back(Notice::SkippedUnplayable { title: failed.title.clone() });
            }
            i.run.insert(failed.id);
            (i.queue.advance().filter(|id| !i.run.contains(id)), i.want_playing)
        };
        match next {
            Some(id) => self.load(id, play, None),
            None => self.halt(),
        }
    }
}

impl Default for Player {
    fn default() -> Player {
        Player::new()
    }
}

thread_local! {
    static PLAYER: Cell<Option<&'static Player>> = const { Cell::new(None) };
}

/// The app's player, made on first use (on the UI thread, where it lives).
pub fn player() -> &'static Player {
    PLAYER.with(|cell| match cell.get() {
        Some(p) => p,
        None => {
            let p: &'static Player = Box::leak(Box::new(Player::new()));
            cell.set(Some(p));
            p
        }
    })
}

/// Makes `p` the app's player (a UI test's, with a fake backend). Call it on the thread that composes.
#[doc(hidden)]
pub fn install_player(p: Player) {
    PLAYER.with(|cell| cell.set(Some(Box::leak(Box::new(p)))));
}

/// How often the player is ticked while it plays (the position moves without a state change).
const TICK_MS: u64 = 500;

/// Drives the app's player while it has a queue: [`Player::tick`] each time the backend's state or the queue
/// changes (KompozR's player states are snapshot states, so reading them here recomposes as they change), and every
/// 500 ms while it plays (a run of failures ends 2 s into a track; an end the state change alone missed is seen).
#[kompozable]
pub fn PlayerTicker() {
    let p = player();
    let active = p.has_queue();
    let key = (active, p.revision.get(), p.backend.state());
    LaunchedEffect(key, async move {
        if !active {
            return;
        }
        loop {
            player().tick();
            if player().backend.state() != BackendState::Playing {
                break;
            }
            delay_ms(TICK_MS).await;
        }
    });
}

/// How many times a patient stream request is asked, a second apart (Konrul reconnecting after a restart).
pub(crate) const PATIENT_ASKS: u32 = 20;

/// Gets the stream URL the player asks for ([`Player::pending_stream`]): Konrul's `files.stream` on a worker (it
/// blocks), the answer handed back on the UI thread ([`Player::stream_ready`]). Keyed on the request's generation: a
/// newer request starts its own; an older answer is ignored by the player. The URL is never logged.
#[kompozable]
pub fn StreamResolver() {
    let request = player().pending_stream();
    let key = request.as_ref().map_or(0, |r| r.generation);
    LaunchedEffect(key, async move {
        let Some(r) = request else { return };
        let generation = r.generation;
        // (a patient request: asked each second for a while; a newer request cancels this one)
        let mut left = if r.patient { PATIENT_ASKS } else { 1 };
        loop {
            let (device, path) = (r.device.clone(), r.path.clone());
            let result =
                with_context_background(Dispatchers::IO, move || async move { crate::remote::stream_url(&device, &path) })
                    .await;
            left -= 1;
            if let Err(code) = &result
                && left == 0
            {
                // (the error's code only: never the device, the path or the address)
                bridge().log(&format!("remote: stream not had ({code})"));
            }
            if result.is_ok() || left == 0 {
                player().stream_ready(generation, result);
                return;
            }
            delay_ms(1_000).await;
        }
    });
}

/// KompozR's `AudioPlayer` as the backend, made on the first track (no engine before anything plays).
///
/// Its states map as: an `error()` → `Failed` (it stays until the next `play_url`; the state is then IDLE); else
/// PLAYING, PAUSED, BUFFERING and IDLE as they are. It never reports `Ended`: the engine's end is PAUSED at the
/// duration (set at once), which the player takes as the end; its `on_playback_ended` callback comes later (a
/// launched job), possibly after the next track opened, so it isn't used.
pub struct KompozBackend {
    player: OnceCell<AudioPlayer>,
    /// The gain set before the engine was made, given to it as it is made.
    volume: Cell<Option<f32>>,
}

impl KompozBackend {
    pub fn new() -> KompozBackend {
        KompozBackend { player: OnceCell::new(), volume: Cell::new(None) }
    }

    fn player(&self) -> &AudioPlayer {
        self.player.get_or_init(|| {
            let p = AudioPlayer::new(AudioMode::default(), CacheConfig::default());
            if let Some(v) = self.volume.get() {
                p.set_volume(v);
            }
            p
        })
    }
}

impl Default for KompozBackend {
    fn default() -> KompozBackend {
        KompozBackend::new()
    }
}

impl Backend for KompozBackend {
    fn playback(&self) -> Option<kompoz::media_engine::MediaPlaybackState> {
        self.player.get().map(AudioPlayer::playback)
    }

    fn open(&self, uri: &str) {
        self.player().play_url(uri);
    }

    fn play(&self) {
        self.player().play();
    }

    fn pause(&self) {
        self.player().pause();
    }

    fn seek(&self, ms: u64) {
        self.player().seek_to(ms as i64);
    }

    fn state(&self) -> BackendState {
        let Some(p) = self.player.get() else { return BackendState::Idle };
        if let Some(e) = p.error() {
            return BackendState::Failed(e.message());
        }
        match p.state() {
            AudioPlayerState::PLAYING => BackendState::Playing,
            AudioPlayerState::PAUSED => BackendState::Paused,
            AudioPlayerState::BUFFERING => BackendState::Buffering,
            AudioPlayerState::IDLE => BackendState::Idle,
        }
    }

    fn position_ms(&self) -> u64 {
        self.player.get().map_or(0, |p| p.position_ms().max(0) as u64)
    }

    fn duration_ms(&self) -> u64 {
        self.player.get().map_or(0, |p| p.duration_ms().max(0) as u64)
    }

    fn set_volume(&self, volume: f32) {
        // (no engine made for it: kept for the one the first track makes)
        self.volume.set(Some(volume));
        if let Some(p) = self.player.get() {
            p.set_volume(volume);
        }
    }
}
