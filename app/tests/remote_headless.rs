//! Tını started by Konrul for another device's message, with no screen: the message Android's broadcast brought goes
//! to the same receiver as one read from Konrul's events, waits for the library when it came before it was read, and
//! the screen's work (`tini::headless::step`) plays it and reports the state with no composition. Against a fake
//! Konrul (`support/fake_relay.rs`); this process is device `b`, the controller `a`. One test at a time: the receiver,
//! the library and the relay's thread are the process's.

#[macro_use]
#[path = "support/json.rs"]
mod json;

#[path = "support/fake_relay.rs"]
#[allow(dead_code)]
mod fake_relay;

use json::At;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tini::player::{Backend, BackendState, Player};
use tini::remote::{receiver, relay};
use tini_konrul::{Ack, Message, Play, decode, encode};
use tini_library::{Library, Track};

const LENGTH: u64 = 180_000;

fn one() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
struct FakeState {
    opens: Vec<String>,
    state: BackendState,
    position: u64,
}

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<FakeState>>);

impl Backend for Fake {
    fn open(&self, uri: &str) {
        let mut s = self.0.borrow_mut();
        s.opens.push(uri.to_string());
        s.position = 0;
        s.state = BackendState::Playing;
    }
    fn play(&self) {
        let mut s = self.0.borrow_mut();
        if matches!(s.state, BackendState::Paused) {
            s.state = BackendState::Playing;
        }
    }
    fn pause(&self) {
        let mut s = self.0.borrow_mut();
        if matches!(s.state, BackendState::Playing | BackendState::Buffering) {
            s.state = BackendState::Paused;
        }
    }
    fn seek(&self, ms: u64) {
        self.0.borrow_mut().position = ms;
    }
    fn state(&self) -> BackendState {
        self.0.borrow().state.clone()
    }
    fn position_ms(&self) -> u64 {
        self.0.borrow().position
    }
    fn duration_ms(&self) -> u64 {
        LENGTH
    }
    fn set_volume(&self, _: f32) {}
}

fn track(id: i64, path: &str) -> Track {
    Track {
        id,
        uri: format!("content://media/external/audio/media/{id}"),
        path: path.into(),
        name: path.rsplit('/').next().unwrap().into(),
        mime: "audio/flac".into(),
        title: format!("Track {id}"),
        artist: Some("Artist".into()),
        album: Some("Album".into()),
        duration_ms: LENGTH,
        ..Track::default()
    }
}

fn tracks() -> Vec<Track> {
    vec![track(1, "Music/A/1.flac"), track(2, "Music/A/2.flac")]
}

/// The fake as device `b` with `a` allowed, the receiver fresh, no screen, the app's library not read yet (empty), and
/// the test's own player knowing the tracks.
fn setup(test: &str) -> (&'static fake_relay::FakeRelay, Player, Fake) {
    let fake = fake_relay::install();
    fake.as_device("b");
    relay::forget();
    receiver::reset();
    tini::remote::trust::reset();
    tini::remote::trust::remember("a", true);
    tini::headless::forget_beat();
    tini::library::forget_library();
    let root = std::env::temp_dir().join(format!("tini-headless-test-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (data, cache): (PathBuf, PathBuf) = (root.join("data"), root.join("cache"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&cache).unwrap();
    let backend = Fake::default();
    let p = Player::with_backend(Box::new(backend.clone()), data, cache);
    p.library_reloaded(Arc::new(Library::new(tracks())));
    (fake, p, backend)
}

fn sent(fake: &fake_relay::FakeRelay) -> Vec<(String, Message)> {
    fake.calls("apps.send")
        .iter()
        .map(|c| (c.at("params").at("device").str().unwrap().to_string(), decode(&c.at("params").at("body")).expect("a message")))
        .collect()
}

fn ok() -> Message {
    Message::Ack(Ack { ok: true, pending: false, error: None })
}

/// A `play` of the two tracks from the first, as JSON text: Android's broadcast extra.
fn play_body() -> String {
    encode(&Message::Play(Play {
        paths: vec!["/storage/emulated/0/Music/A/1.flac".into(), "/storage/emulated/0/Music/A/2.flac".into()],
        index: 0,
        position_ms: 0,
        playing: true,
        shuffle: false,
        repeat: "off".into(),
        ..Default::default()
    }))
    .to_string()
}

/// Waits (up to 3 s) until `f` holds, the relay's thread doing its part meanwhile.
fn until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(3);
    while !f() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn play_before_ui_starts_playback() {
    let _one = one();
    let (fake, p, backend) = setup("before-ui");
    // (Konrul's broadcast, right after it started Tını: nothing composed, the library not read yet)
    tini::remote::incoming_broadcast("a", "tini", &play_body());
    // (it waits for the library: no answer yet, nothing played)
    std::thread::sleep(Duration::from_millis(200));
    assert!(sent(fake).is_empty());
    assert!(tini::headless::step(&p, Instant::now()).is_empty());
    assert!(backend.0.borrow().opens.is_empty());

    // (the library read: the play handled, acked, the music started by the screen's work, its state reported)
    tini::library::read_library(Library::new(tracks()));
    until("the play acked", || sent(fake) == vec![("a".to_string(), ok())]);
    assert_eq!(receiver::controller().as_deref(), Some("a"));
    assert_eq!(fake.world().serving, vec![true]);
    let out = tini::headless::step(&p, Instant::now());
    assert_eq!(p.queue_ids(), vec![1, 2]);
    assert!(p.is_playing());
    assert_eq!(backend.0.borrow().opens.len(), 1);
    let [(to, Message::State(state))] = out.as_slice() else { panic!("a state to send: {out:?}") };
    assert_eq!(to, "a");
    assert_eq!(state.path, "/storage/emulated/0/Music/A/1.flac");
    assert!(state.playing);
    receiver::send_all(out);
    assert!(matches!(sent(fake).last(), Some((_, Message::State(_)))));

    // (the controller takes it back: the session ends, the platform told)
    tini::remote::incoming_broadcast("a", "tini", &encode(&Message::TakeBack).to_string());
    until("the session ended", || receiver::controller().is_none());
    assert_eq!(fake.world().serving, vec![true, false]);
}

#[test]
fn the_screen_does_its_own_work() {
    let _one = one();
    let (fake, p, backend) = setup("screen");
    tini::library::read_library(Library::new(tracks()));
    tini::remote::incoming_broadcast("a", "tini", &play_body());
    until("the play acked", || sent(fake) == vec![("a".to_string(), ok())]);
    // (the screen's coroutines run: the headless round leaves the player to them)
    tini::headless::beat();
    assert!(tini::headless::screen_alive());
    assert!(tini::headless::step(&p, Instant::now()).is_empty());
    assert!(backend.0.borrow().opens.is_empty());
    // (the screen gone: the round does it)
    tini::headless::forget_beat();
    assert!(!tini::headless::step(&p, Instant::now()).is_empty());
    assert_eq!(backend.0.borrow().opens.len(), 1);
}

#[test]
fn a_broadcast_of_another_app_or_body_is_dropped() {
    let _one = one();
    let (fake, p, backend) = setup("dropped");
    tini::library::read_library(Library::new(tracks()));
    tini::remote::incoming_broadcast("a", "sergi", &play_body());
    tini::remote::incoming_broadcast("a", "tini", "not json");
    tini::remote::incoming_broadcast("a", "tini", r#"{"tini":99,"type":"play"}"#);
    std::thread::sleep(Duration::from_millis(200));
    assert!(sent(fake).is_empty());
    assert_eq!(receiver::controller(), None);
    assert!(tini::headless::step(&p, Instant::now()).is_empty());
    assert!(backend.0.borrow().opens.is_empty());
}

fn refused(code: &str) -> Message {
    Message::Ack(Ack { ok: false, pending: false, error: Some(code.into()) })
}

/// The play as the relay's thread hands it, read from Konrul `ago`.
fn incoming_play(ago: Duration) -> relay::Incoming {
    let Some(message) = decode(&kompoz::prelude::Json.parse_to_json_element(&play_body())) else { panic!("a play") };
    relay::Incoming { device: "a".into(), message, received: Instant::now() - ago }
}

#[test]
fn a_held_play_read_too_long_ago_is_refused_scanning() {
    let _one = one();
    let (fake, p, backend) = setup("held-too-long");
    // (read from Konrul 9 s ago, handled now: its controller's 10 s are nearly gone)
    receiver::receive(incoming_play(Duration::from_secs(9)));
    assert!(sent(fake).is_empty());
    tini::library::read_library(Library::new(tracks()));
    until("refused", || sent(fake) == vec![("a".to_string(), refused("scanning"))]);
    assert_eq!(receiver::controller(), None);
    assert!(tini::headless::step(&p, Instant::now()).is_empty());
    assert!(backend.0.borrow().opens.is_empty());
}

#[test]
fn bye_drops_a_held_play() {
    let _one = one();
    let (fake, p, backend) = setup("held-bye");
    receiver::receive(incoming_play(Duration::ZERO));
    assert!(tini::headless::pump_wanted());
    receiver::handle("a", Message::Bye(tini_konrul::Bye { from: Some(tini_konrul::Side::Controller) }));
    assert!(!tini::headless::pump_wanted());
    tini::library::read_library(Library::new(tracks()));
    std::thread::sleep(Duration::from_millis(200));
    assert!(sent(fake).is_empty());
    assert_eq!(receiver::controller(), None);
    assert!(tini::headless::step(&p, Instant::now()).is_empty());
    assert!(backend.0.borrow().opens.is_empty());
}

#[test]
fn the_round_is_wanted_only_around_a_session() {
    let _one = one();
    let (fake, p, _) = setup("wanted");
    tini::library::read_library(Library::new(tracks()));
    assert!(!tini::headless::pump_wanted());
    tini::remote::incoming_broadcast("a", "tini", &play_body());
    until("the play acked", || sent(fake) == vec![("a".to_string(), ok())]);
    assert!(tini::headless::pump_wanted());
    receiver::send_all(tini::headless::step(&p, Instant::now()));
    receiver::handle("a", Message::TakeBack);
    // (the session's end still to apply: wanted until it is)
    assert!(tini::headless::pump_wanted());
    receiver::send_all(tini::headless::step(&p, Instant::now()));
    assert!(!tini::headless::pump_wanted());
}
