//! The player glue: Tını's queue driving a backend, tested with a fake backend that records what it is asked.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use tini::player::{Backend, BackendState, Notice, Player};
use tini_konrul::RemoteTrack;
use tini_library::{Library, Repeat, Track};

const LENGTH: u64 = 180_000;

#[derive(Default)]
struct FakeState {
    opens: Vec<String>,
    seeks: Vec<u64>,
    /// "play" / "pause", in order.
    commands: Vec<&'static str>,
    state: BackendState,
    position: u64,
    duration: u64,
    /// The uris that fail as they open.
    failing: HashSet<String>,
}

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<FakeState>>);

impl Fake {
    fn opens(&self) -> Vec<String> {
        self.0.borrow().opens.clone()
    }
    fn fail(&self, id: i64) {
        self.0.borrow_mut().failing.insert(uri(id));
    }
    fn set(&self, state: BackendState, position: u64) {
        let mut s = self.0.borrow_mut();
        s.state = state;
        s.position = position;
    }
}

impl Backend for Fake {
    fn open(&self, uri: &str) {
        let mut s = self.0.borrow_mut();
        s.opens.push(uri.to_string());
        s.position = 0;
        if s.failing.contains(uri) {
            s.duration = 0;
            s.state = BackendState::Failed("cannot open".into());
        } else {
            s.duration = LENGTH;
            s.state = BackendState::Playing;
        }
    }
    fn play(&self) {
        let mut s = self.0.borrow_mut();
        s.commands.push("play");
        if matches!(s.state, BackendState::Paused | BackendState::Ended) {
            s.state = BackendState::Playing;
        }
    }
    fn pause(&self) {
        let mut s = self.0.borrow_mut();
        s.commands.push("pause");
        if matches!(s.state, BackendState::Playing | BackendState::Buffering) {
            s.state = BackendState::Paused;
        }
    }
    fn seek(&self, ms: u64) {
        let mut s = self.0.borrow_mut();
        s.seeks.push(ms);
        s.position = ms;
    }
    fn state(&self) -> BackendState {
        self.0.borrow().state.clone()
    }
    fn position_ms(&self) -> u64 {
        self.0.borrow().position
    }
    fn duration_ms(&self) -> u64 {
        self.0.borrow().duration
    }
}

fn uri(id: i64) -> String {
    format!("content://media/external/audio/media/{id}")
}

fn track(id: i64, name: &str, mime: &str) -> Track {
    Track {
        id,
        uri: uri(id),
        path: format!("Music/{name}"),
        name: name.into(),
        mime: mime.into(),
        title: format!("Track {id}"),
        duration_ms: LENGTH,
        ..Track::default()
    }
}

fn flac(id: i64) -> Track {
    track(id, &format!("{id}.flac"), "audio/flac")
}

/// Fresh, empty data and cache folders of one test.
fn dirs(test: &str) -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("tini-player-test-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (data, cache) = (root.join("data"), root.join("cache"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&cache).unwrap();
    (data, cache)
}

fn player_with(test: &str, tracks: Vec<Track>) -> (Player, Fake, PathBuf, PathBuf) {
    let (data, cache) = dirs(test);
    let fake = Fake::default();
    let p = Player::with_backend(Box::new(fake.clone()), data.clone(), cache.clone());
    p.library_reloaded(Arc::new(Library::new(tracks)));
    (p, fake, data, cache)
}

fn ticks(p: &Player, n: usize) {
    for _ in 0..n {
        p.tick();
    }
}

#[test]
fn no_engine_no_playback() {
    let (p, _, _, _) = player_with("no-playback", vec![flac(1), flac(2)]);
    assert!(p.playback().is_none());
    p.play_list(vec![1, 2], 0);
    // (a test's fake: no engine, so no spectrum to draw)
    assert!(p.playback().is_none());
}

#[test]
fn play_list_opens_start_track() {
    let (p, fake, _, _) = player_with("opens", vec![flac(1), flac(2), flac(3)]);
    p.play_list(vec![1, 2, 3], 1);
    assert_eq!(fake.opens(), vec![uri(2)]);
    assert_eq!(p.queue_ids(), vec![1, 2, 3]);
    assert_eq!(p.current_index(), Some(1));
    assert_eq!(p.current().map(|t| t.id), Some(2));
    assert!(p.is_playing());
}

#[test]
fn end_of_track_advances() {
    let (p, fake, _, _) = player_with("end", vec![flac(1), flac(2), flac(3)]);
    p.play_list(vec![1, 2, 3], 0);
    // A track that plays to its end: paused at its duration.
    fake.set(BackendState::Paused, LENGTH);
    p.tick();
    assert_eq!(fake.opens(), vec![uri(1), uri(2)]);
    assert_eq!(p.current_index(), Some(1));
    // The engine saying so.
    fake.set(BackendState::Ended, LENGTH);
    p.tick();
    assert_eq!(fake.opens(), vec![uri(1), uri(2), uri(3)]);
    // The last one ends: the queue stops there, nothing more is opened.
    fake.set(BackendState::Ended, LENGTH);
    ticks(&p, 3);
    assert_eq!(fake.opens().len(), 3);
    assert_eq!(p.current_index(), Some(2));
    assert!(!p.is_playing());
}

#[test]
fn paused_by_the_user_near_the_end_does_not_advance() {
    let (p, fake, _, _) = player_with("user-pause", vec![flac(1), flac(2)]);
    p.play_list(vec![1, 2], 0);
    p.toggle();
    fake.set(BackendState::Paused, LENGTH - 100);
    ticks(&p, 2);
    assert_eq!(fake.opens(), vec![uri(1)]);
    assert!(!p.is_playing());
}

#[test]
fn failed_track_is_skipped_once() {
    let (p, fake, _, _) = player_with("skip", vec![flac(1), flac(2), flac(3)]);
    fake.fail(1);
    p.play_list(vec![1, 2, 3], 0);
    ticks(&p, 5);
    assert_eq!(fake.opens(), vec![uri(1), uri(2)]);
    assert_eq!(p.current_index(), Some(1));
    assert_eq!(p.take_notice(), Some(Notice::SkippedUnplayable { title: "Track 1".into() }));
    assert_eq!(p.take_notice(), None);
    // A FLAC that fails is not remembered as unplayable (only AAC that may be ALAC is).
    assert!(p.known_unplayable().is_empty());
}

#[test]
fn all_failing_stops_at_end() {
    let (p, fake, _, _) = player_with("all-fail", vec![flac(1), flac(2), flac(3)]);
    for id in 1..=3 {
        fake.fail(id);
    }
    // Even repeating the queue, the same failures are never gone over again.
    p.set_repeat(Repeat::All);
    p.play_list(vec![1, 2, 3], 0);
    ticks(&p, 20);
    assert_eq!(fake.opens(), vec![uri(1), uri(2), uri(3)]);
    assert!(!p.is_playing());
    assert!(matches!(p.take_notice(), Some(Notice::SkippedUnplayable { .. })));
    assert_eq!(p.take_notice(), None);
}

#[test]
fn previous_restarts_after_three_seconds() {
    let (p, fake, _, _) = player_with("previous", vec![flac(1), flac(2), flac(3)]);
    p.play_list(vec![1, 2, 3], 1);
    fake.set(BackendState::Playing, 5_000);
    p.previous();
    assert_eq!(fake.0.borrow().seeks, vec![0]);
    assert_eq!(fake.opens(), vec![uri(2)]);
    assert_eq!(p.current_index(), Some(1));
    fake.set(BackendState::Playing, 1_000);
    p.previous();
    assert_eq!(fake.opens(), vec![uri(2), uri(1)]);
    assert_eq!(p.current_index(), Some(0));
}

#[test]
fn restore_is_paused_at_saved_position() {
    let (p, fake, data, cache) = player_with("restore", vec![flac(1), flac(2), flac(3)]);
    p.play_list(vec![1, 2, 3], 1);
    p.seek(42_000);
    assert_eq!(fake.0.borrow().seeks, vec![42_000]);
    p.save();
    drop(p);

    let fake = Fake::default();
    let p = Player::with_backend(Box::new(fake.clone()), data, cache);
    p.library_reloaded(Arc::new(Library::new(vec![flac(1), flac(2), flac(3)])));
    p.restore();
    assert_eq!(p.queue_ids(), vec![1, 2, 3]);
    assert_eq!(p.current_index(), Some(1));
    assert!(!p.is_playing());
    assert_eq!(p.position_ms(), 42_000);
    assert_eq!(fake.opens(), vec![uri(2)]);
    ticks(&p, 2);
    let s = fake.0.borrow();
    assert_eq!(s.seeks, vec![42_000]);
    assert_eq!(s.state, BackendState::Paused);
    assert_eq!(s.commands.last(), Some(&"pause"));
    drop(s);
    assert_eq!(p.position_ms(), 42_000);
    assert!(!p.is_playing());
}

#[test]
fn restore_drops_tracks_gone_from_library() {
    let (p, fake, data, cache) = player_with("restore-gone", vec![flac(1), flac(2), flac(3)]);
    p.play_list(vec![1, 2, 3], 1);
    p.seek(42_000);
    assert_eq!(fake.0.borrow().seeks, vec![42_000]);
    p.save();
    drop(p);

    // Track 2, the saved current one, was deleted between sessions: the next one is current, paused at its start.
    let fake = Fake::default();
    let p = Player::with_backend(Box::new(fake.clone()), data, cache);
    p.library_reloaded(Arc::new(Library::new(vec![flac(1), flac(3)])));
    p.restore();
    assert_eq!(p.queue_ids(), vec![1, 3]);
    assert_eq!(p.current().map(|t| t.id), Some(3));
    assert!(!p.is_playing());
    assert_eq!(fake.opens(), vec![uri(3)]);
    ticks(&p, 2);
    let s = fake.0.borrow();
    assert!(s.seeks.is_empty());
    assert_eq!(s.state, BackendState::Paused);
    drop(s);
    assert!(!p.is_playing());
}

#[test]
fn failed_aac_is_remembered_unplayable() {
    let aac = track(2, "2.m4a", "audio/mp4");
    let (p, fake, data, cache) = player_with("aac", vec![flac(1), aac.clone(), flac(3)]);
    fake.fail(2);
    p.play_list(vec![1, 2, 3], 1);
    ticks(&p, 3);
    assert_eq!(fake.opens(), vec![uri(2), uri(3)]);
    let written = std::fs::read_to_string(cache.join("unplayable.txt")).unwrap();
    assert_eq!(written.lines().collect::<Vec<_>>(), vec!["2"]);
    assert_eq!(p.known_unplayable(), HashSet::from([2]));

    // From then on it is never queued, and the start shifts to what stays.
    p.play_list(vec![1, 2, 3], 2);
    assert_eq!(p.queue_ids(), vec![1, 3]);
    assert_eq!(p.current_index(), Some(1));
    assert_eq!(fake.opens().last(), Some(&uri(3)));

    // Another run of the app knows it too.
    let p2 = Player::with_backend(Box::new(Fake::default()), data, cache);
    assert_eq!(p2.known_unplayable(), HashSet::from([2]));
}

#[test]
fn unplayable_tracks_are_never_queued() {
    let alac = track(2, "2.m4a", "audio/alac");
    let (p, fake, _, _) = player_with("unplayable", vec![flac(1), alac, flac(3)]);
    p.play_list(vec![1, 2, 3], 2);
    assert_eq!(p.queue_ids(), vec![1, 3]);
    assert_eq!(p.current_index(), Some(1));
    assert_eq!(fake.opens(), vec![uri(3)]);
    assert_eq!(p.take_notice(), None);

    // Started on the unplayable one: the next playable one plays.
    p.play_list(vec![1, 2, 3], 1);
    assert_eq!(p.current_index(), Some(1));
    assert_eq!(fake.opens().last(), Some(&uri(3)));

    // Nothing playable at all: said so, and the queue is left as it was.
    p.play_list(vec![2], 0);
    assert_eq!(p.take_notice(), Some(Notice::NotSupportedYet { format: "ALAC" }));
    assert_eq!(p.queue_ids(), vec![1, 3]);
    assert_eq!(fake.opens().len(), 2);
}

#[test]
fn library_reload_drops_missing_tracks() {
    let (p, fake, _, _) = player_with("reload", vec![flac(1), flac(2), flac(3)]);
    p.play_list(vec![1, 2, 3], 1);
    p.library_reloaded(Arc::new(Library::new(vec![flac(1), flac(3)])));
    assert_eq!(p.queue_ids(), vec![1, 3]);
    assert_eq!(p.current_index(), Some(1));
    assert_eq!(fake.opens().last(), Some(&uri(3)));
}

#[test]
fn restored_track_that_fails_moves_on_paused() {
    let (p, _, data, cache) = player_with("restore-fail", vec![flac(1), flac(2)]);
    p.play_list(vec![1, 2], 0);
    p.save();
    drop(p);

    let fake = Fake::default();
    fake.fail(1);
    let p = Player::with_backend(Box::new(fake.clone()), data, cache);
    p.library_reloaded(Arc::new(Library::new(vec![flac(1), flac(2)])));
    p.restore();
    ticks(&p, 3);
    assert_eq!(fake.opens(), vec![uri(1), uri(2)]);
    assert_eq!(p.current_index(), Some(1));
    assert!(!p.is_playing());
    assert_eq!(fake.0.borrow().state, BackendState::Paused);
}

#[test]
fn late_ended_callback_does_not_skip_a_track() {
    let (p, fake, _, _) = player_with("late-end", vec![flac(1), flac(2), flac(3)]);
    p.play_list(vec![1, 2, 3], 0);
    // The engine's end: paused at the duration, seen first.
    fake.set(BackendState::Paused, LENGTH);
    p.tick();
    assert_eq!(fake.opens(), vec![uri(1), uri(2)]);
    // Its "ended" callback arrives late, once the next track is open and at its start.
    fake.set(BackendState::Ended, 0);
    ticks(&p, 3);
    assert_eq!(fake.opens(), vec![uri(1), uri(2)]);
    assert_eq!(p.current_index(), Some(1));
}

#[test]
fn tracks_failing_on_first_decode_stop_after_one_pass() {
    let (p, fake, _, _) = player_with("decode-fail", vec![flac(1), flac(2), flac(3)]);
    p.set_repeat(Repeat::All);
    p.play_list(vec![1, 2, 3], 0);
    // Each track opens and reports playing, then fails before it has really played.
    // (a tick sees it playing first, then the failure)
    for _ in 0..30 {
        let playing = fake.0.borrow().state == BackendState::Playing;
        p.tick();
        if playing {
            fake.set(BackendState::Failed("decode".into()), 500);
        }
    }
    assert_eq!(fake.opens(), vec![uri(1), uri(2), uri(3)]);
    assert!(!p.is_playing());
    assert!(matches!(p.take_notice(), Some(Notice::SkippedUnplayable { .. })));
    assert_eq!(p.take_notice(), None);
}

#[test]
fn seek_after_a_failure_stop_does_not_skip_again() {
    let (p, fake, _, _) = player_with("seek-after-fail", vec![flac(1), flac(2)]);
    fake.fail(1);
    fake.fail(2);
    p.play_list(vec![1, 2], 0);
    ticks(&p, 5);
    assert_eq!(fake.opens(), vec![uri(1), uri(2)]);
    p.seek(10_000);
    ticks(&p, 5);
    assert_eq!(fake.opens(), vec![uri(1), uri(2)]);
    assert!(!p.is_playing());
    // One notice for the one run: the seek didn't act on the failure again.
    assert!(matches!(p.take_notice(), Some(Notice::SkippedUnplayable { .. })));
    assert_eq!(p.take_notice(), None);
}

#[test]
fn run_clears_after_a_track_plays_to_its_end() {
    let (p, fake, _, _) = player_with("run-end", vec![flac(1), flac(2), flac(3)]);
    fake.fail(1);
    fake.fail(3);
    p.play_list(vec![1, 2, 3], 0);
    ticks(&p, 2);
    assert!(matches!(p.take_notice(), Some(Notice::SkippedUnplayable { .. })));
    // Track 2 plays to its end without a tick seeing it past 2 s; track 3 then fails: a new run, a new notice.
    fake.set(BackendState::Paused, LENGTH);
    ticks(&p, 3);
    assert_eq!(fake.opens(), vec![uri(1), uri(2), uri(3)]);
    assert_eq!(p.take_notice(), Some(Notice::SkippedUnplayable { title: "Track 3".into() }));
}

#[test]
fn run_clears_after_two_seconds_of_play() {
    let (p, fake, _, _) = player_with("run-2s", vec![flac(1), flac(2), flac(3)]);
    fake.fail(1);
    p.play_list(vec![1, 2, 3], 0);
    ticks(&p, 2);
    assert!(matches!(p.take_notice(), Some(Notice::SkippedUnplayable { .. })));
    // Track 2 plays past 2 s, then fails: a new run, a new notice, and track 3 plays.
    fake.set(BackendState::Playing, 2_500);
    p.tick();
    fake.set(BackendState::Failed("decode".into()), 2_600);
    ticks(&p, 2);
    assert_eq!(p.take_notice(), Some(Notice::SkippedUnplayable { title: "Track 2".into() }));
    assert_eq!(fake.opens(), vec![uri(1), uri(2), uri(3)]);
    // Under 2 s it stays one run: track 3 failing early says nothing more.
    fake.set(BackendState::Playing, 500);
    p.tick();
    fake.set(BackendState::Failed("decode".into()), 600);
    ticks(&p, 2);
    assert_eq!(p.take_notice(), None);
}

#[test]
fn queue_entries_keep_their_keys() {
    let (p, _, _, _) = player_with("keys", vec![flac(1), flac(2), flac(3)]);
    p.play_list(vec![1, 2, 3], 0);
    p.add(&[3]);
    let k = p.queue_keys();
    assert_eq!(k.len(), 4);
    assert_eq!(k.iter().collect::<HashSet<_>>().len(), 4);
    // The first copy of track 3 removed: the second keeps its own key.
    p.remove(2);
    assert_eq!(p.queue_ids(), vec![1, 2, 3]);
    assert_eq!(p.queue_keys(), vec![k[0], k[1], k[3]]);
    // Moved: the key goes with its entry.
    p.move_item(2, 0);
    assert_eq!(p.queue_keys(), vec![k[3], k[0], k[1]]);
    // Shuffled and back: each entry keeps its key.
    p.set_shuffle(true);
    p.set_shuffle(false);
    assert_eq!(p.queue_keys(), vec![k[3], k[0], k[1]]);
}

// ---- another device's tracks ----

const URL_A: &str = "http://127.0.0.1:1/ta/a.flac";
const URL_B: &str = "http://127.0.0.1:1/tb/b.flac";

/// Track `n` of device d1's music.
fn remote(n: u32) -> RemoteTrack {
    RemoteTrack {
        device: "d1".into(),
        item: n.into(),
        path: format!("/home/k/Music/{n}.flac"),
        name: format!("{n}.flac"),
        size: 1,
        title: format!("Remote {n}"),
        artist: "Ar".into(),
        album: "Al".into(),
        track: n,
        duration_ms: LENGTH,
        ..Default::default()
    }
}

fn rid(n: u32) -> i64 {
    remote(n).to_track().id
}

impl Fake {
    fn seeks(&self) -> Vec<u64> {
        self.0.borrow().seeks.clone()
    }
}

#[test]
fn remote_track_opens_its_stream_url() {
    let (p, fake, _, _) = player_with("remote-open", vec![flac(1)]);
    p.know(vec![remote(1)]);
    p.play_list(vec![rid(1)], 0);
    // Not opened before its URL is known: asked for.
    assert!(fake.opens().is_empty());
    let req = p.pending_stream().expect("a stream request");
    assert_eq!((req.device.as_str(), req.path.as_str()), ("d1", "/home/k/Music/1.flac"));
    assert_eq!(p.current().map(|t| t.id), Some(rid(1)));
    assert_eq!(p.current_device().as_deref(), Some("d1"));
    assert!(p.is_playing());
    ticks(&p, 3);
    assert!(fake.opens().is_empty());
    p.stream_ready(req.generation, Ok(URL_A.into()));
    assert_eq!(fake.opens(), vec![URL_A.to_string()]);
    assert_eq!(fake.0.borrow().state, BackendState::Playing);
    assert!(p.is_playing());
    assert_eq!(p.pending_stream(), None);
    // A local track has no device.
    p.play_list(vec![1], 0);
    assert_eq!(p.current_device(), None);
}

#[test]
fn stale_generation_is_ignored() {
    let (p, fake, _, _) = player_with("remote-stale-gen", vec![]);
    p.know(vec![remote(1), remote(2)]);
    p.play_list(vec![rid(1), rid(2)], 0);
    let first = p.pending_stream().unwrap();
    p.next();
    let second = p.pending_stream().unwrap();
    assert_ne!(first.generation, second.generation);
    assert_eq!(second.path, "/home/k/Music/2.flac");
    // The first track's answer comes late: nothing opens.
    p.stream_ready(first.generation, Ok(URL_A.into()));
    assert!(fake.opens().is_empty());
    p.stream_ready(second.generation, Ok(URL_B.into()));
    assert_eq!(fake.opens(), vec![URL_B.to_string()]);
    // Answered once: the same answer again does nothing.
    p.stream_ready(second.generation, Ok(URL_A.into()));
    assert_eq!(fake.opens(), vec![URL_B.to_string()]);
}

#[test]
fn stale_stream_url_is_asked_again_once() {
    let (p, fake, _, _) = player_with("remote-stale-url", vec![]);
    p.know(vec![remote(1), remote(2)]);
    p.play_list(vec![rid(1), rid(2)], 0);
    let req = p.pending_stream().unwrap();
    p.stream_ready(req.generation, Ok(URL_A.into()));
    ticks(&p, 2);
    // It plays a while; then Konrul restarts: the URL dies, and the backend says 0 once it failed.
    fake.set(BackendState::Playing, 42_000);
    ticks(&p, 2);
    fake.set(BackendState::Failed("connection refused".into()), 0);
    ticks(&p, 3);
    let again = p.pending_stream().expect("asked again");
    assert_ne!(again.generation, req.generation);
    assert_eq!(again.path, "/home/k/Music/1.flac");
    assert_eq!(p.current().map(|t| t.id), Some(rid(1)));
    assert_eq!(p.take_notice(), None);
    // The new URL opens where it was (the last position seen playing).
    p.stream_ready(again.generation, Ok(URL_B.into()));
    ticks(&p, 2);
    assert_eq!(fake.seeks(), vec![42_000]);
    assert_eq!(p.position_ms(), 42_000);
    // The new one fails too: skipped, said once.
    fake.set(BackendState::Failed("connection refused".into()), 0);
    ticks(&p, 3);
    assert_eq!(fake.opens(), vec![URL_A.to_string(), URL_B.to_string()]);
    assert_eq!(p.current().map(|t| t.id), Some(rid(2)));
    assert_eq!(p.pending_stream().map(|r| r.path), Some("/home/k/Music/2.flac".into()));
    assert_eq!(p.take_notice(), Some(Notice::SkippedUnplayable { title: "Remote 1".into() }));
    assert_eq!(p.take_notice(), None);
    // Not remembered as unplayable (only local AAC is).
    assert!(p.known_unplayable().is_empty());
}

#[test]
fn cut_stream_paused_at_its_end_is_asked_again() {
    let (p, fake, _, _) = player_with("remote-cut", vec![]);
    p.know(vec![remote(1), remote(2)]);
    p.play_list(vec![rid(1), rid(2)], 0);
    let req = p.pending_stream().unwrap();
    p.stream_ready(req.generation, Ok(URL_A.into()));
    fake.set(BackendState::Playing, 59_000);
    ticks(&p, 2);
    // Konrul restarts: the engine reads the dead stream as its end, paused at the duration at once.
    fake.set(BackendState::Paused, LENGTH);
    ticks(&p, 3);
    let again = p.pending_stream().expect("asked again, not ended");
    assert_ne!(again.generation, req.generation);
    // (Konrul may still be reconnecting: asked patiently, not skipped on its first error)
    assert!(!req.patient);
    assert!(again.patient);
    assert_eq!(again.path, "/home/k/Music/1.flac");
    assert_eq!(p.current().map(|t| t.id), Some(rid(1)));
    assert!(p.is_playing());
    // The new URL opens where it was cut.
    p.stream_ready(again.generation, Ok(URL_B.into()));
    ticks(&p, 2);
    assert_eq!(fake.seeks(), vec![59_000]);
    assert_eq!(p.current().map(|t| t.id), Some(rid(1)));
}

#[test]
fn remote_track_played_to_its_end_goes_on() {
    let (p, fake, _, _) = player_with("remote-end", vec![]);
    p.know(vec![remote(1), remote(2)]);
    p.play_list(vec![rid(1), rid(2)], 0);
    let req = p.pending_stream().unwrap();
    p.stream_ready(req.generation, Ok(URL_A.into()));
    fake.set(BackendState::Playing, LENGTH - 400);
    ticks(&p, 2);
    fake.set(BackendState::Paused, LENGTH);
    ticks(&p, 3);
    assert_eq!(p.current().map(|t| t.id), Some(rid(2)));
    assert_eq!(p.pending_stream().map(|r| r.path), Some("/home/k/Music/2.flac".into()));
}

#[test]
fn remote_track_seeked_to_its_end_goes_on() {
    let (p, fake, _, _) = player_with("remote-seek-end", vec![]);
    p.know(vec![remote(1), remote(2)]);
    p.play_list(vec![rid(1), rid(2)], 0);
    let req = p.pending_stream().unwrap();
    p.stream_ready(req.generation, Ok(URL_A.into()));
    fake.set(BackendState::Playing, 10_000);
    ticks(&p, 2);
    // The user drags to the very end: an end, not a cut.
    p.seek(LENGTH);
    fake.set(BackendState::Paused, LENGTH);
    ticks(&p, 3);
    assert_eq!(p.current().map(|t| t.id), Some(rid(2)));
}

#[test]
fn resolve_error_while_playing_skips() {
    let (p, fake, _, _) = player_with("remote-error", vec![flac(2)]);
    p.know(vec![remote(1)]);
    p.play_list(vec![rid(1), 2], 0);
    let req = p.pending_stream().unwrap();
    p.stream_ready(req.generation, Err("device_offline".into()));
    assert_eq!(fake.opens(), vec![uri(2)]);
    assert_eq!(p.current().map(|t| t.id), Some(2));
    assert!(p.is_playing());
    assert_eq!(p.take_notice(), Some(Notice::SkippedUnplayable { title: "Remote 1".into() }));
    assert_eq!(p.take_notice(), None);
}

/// A queue of device d1's track 1 then local track 2 saved while track 1 played, read by a new player.
fn restored(test: &str) -> (Player, Fake, PathBuf) {
    let (p, _, data, cache) = player_with(test, vec![flac(2)]);
    p.know(vec![remote(1)]);
    p.play_list(vec![rid(1), 2], 0);
    let req = p.pending_stream().unwrap();
    p.stream_ready(req.generation, Ok(URL_A.into()));
    p.save();
    drop(p);

    let fake = Fake::default();
    let p = Player::with_backend(Box::new(fake.clone()), data.clone(), cache);
    p.library_reloaded(Arc::new(Library::new(vec![flac(2)])));
    p.restore();
    (p, fake, data)
}

#[test]
fn restore_keeps_remote_tracks() {
    let (p, fake, data) = restored("remote-restore");
    assert!(std::fs::read_to_string(data.join("remote.txt")).unwrap().contains("/home/k/Music/1.flac"));
    assert_eq!(p.queue_ids(), vec![rid(1), 2]);
    assert_eq!(p.current().map(|t| (t.id, t.title)), Some((rid(1), "Remote 1".into())));
    assert!(!p.is_playing());
    // Paused, and its URL asked for again (the old one died with the last run).
    assert!(fake.opens().is_empty());
    let req = p.pending_stream().expect("a stream request");
    assert_eq!(req.path, "/home/k/Music/1.flac");
    p.stream_ready(req.generation, Ok(URL_B.into()));
    assert_eq!(fake.opens(), vec![URL_B.to_string()]);
    assert_eq!(fake.0.borrow().state, BackendState::Paused);
    assert!(!p.is_playing());
}

#[test]
fn paused_resolve_failure_stays_current() {
    let (p, fake, _) = restored("remote-paused-fail");
    let req = p.pending_stream().unwrap();
    p.stream_ready(req.generation, Err("device_offline".into()));
    ticks(&p, 3);
    assert_eq!(p.current().map(|t| t.id), Some(rid(1)));
    assert!(fake.opens().is_empty());
    assert!(!p.is_playing());
    assert_eq!(p.pending_stream(), None);
    assert_eq!(p.take_notice(), None);
    // Play tries the device again.
    p.toggle();
    let again = p.pending_stream().expect("asked again");
    assert_ne!(again.generation, req.generation);
    assert!(p.is_playing());
    // Still away: skipped with the message.
    p.stream_ready(again.generation, Err("device_offline".into()));
    assert_eq!(fake.opens(), vec![uri(2)]);
    assert_eq!(p.take_notice(), Some(Notice::SkippedUnplayable { title: "Remote 1".into() }));
}

#[test]
fn library_reload_keeps_known_remote_ids() {
    let (p, fake, _, _) = player_with("remote-reload", vec![flac(2), flac(3)]);
    p.know(vec![remote(1)]);
    p.play_list(vec![rid(1), 2, 3], 0);
    let req = p.pending_stream().unwrap();
    p.library_reloaded(Arc::new(Library::new(vec![flac(2)])));
    assert_eq!(p.queue_ids(), vec![rid(1), 2]);
    assert_eq!(p.current().map(|t| t.id), Some(rid(1)));
    // The same request: the reload didn't open the track again.
    assert_eq!(p.pending_stream(), Some(req));
    assert!(fake.opens().is_empty());
}

#[test]
fn shown_is_the_local_current_track() {
    let (p, _, _, _) = player_with("shown", vec![flac(1)]);
    // (no queue: nothing shown)
    assert_eq!(p.shown(), None);
    p.play_list(vec![1], 0);
    assert_eq!(
        p.shown(),
        Some(tini::platform::Shown { uri: uri(1), mime: "audio/flac".into(), name: "1.flac".into() })
    );
    // (another device's track is not on this phone: nothing to fling)
    p.know(vec![remote(2)]);
    p.play_list(vec![rid(2)], 0);
    assert_eq!(p.shown(), None);
}

#[test]
fn another_app_s_remote_songs_replace_the_queue_and_stream_from_their_device() {
    let (p, fake, _, _) = player_with("remote-open-asked", vec![flac(1)]);
    p.play_list(vec![1], 0);
    let open = tini::open_remote::RemoteOpen::new("p9", vec!["/sdcard/Music/a.mp3".into(), "/sdcard/Music/b.flac".into()], 1).unwrap();
    tini::open_remote::play(&p, &open);
    assert_eq!(p.queue_ids().len(), 2);
    assert_eq!(p.current_index(), Some(1));
    assert_eq!(p.current().map(|t| t.title), Some("b".to_string()));
    let req = p.pending_stream().expect("a stream request");
    assert_eq!((req.device.as_str(), req.path.as_str()), ("p9", "/sdcard/Music/b.flac"));
    p.stream_ready(req.generation, Ok(URL_B.into()));
    assert_eq!(fake.opens().last().map(String::as_str), Some(URL_B));
}
