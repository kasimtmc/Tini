//! Asking once: a device that wants to control this Tını is asked about the first time (a dialog while Tını is in
//! front, else a notification through the bridge), the answer remembered; against a fake Konrul
//! (`support/fake_relay.rs`). This process is device `b`; the controller is `a`. Messages are handed to the receiver
//! directly (as the relay's thread would); an answer's `play` goes through the relay's thread, so its `ack` is waited
//! for. The tests share the process's receiver and settings: one at a time.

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
use tini::konrul::{KonrulState, set_konrul_state};
use tini::player::{Backend, BackendState, Player};
use tini::remote::relay;
use tini::remote::{receiver, trust};
use tini::settings::{self, Language};
use tini_konrul::{Ack, Device, Message, Play, decode};
use tini_library::{Library, Track};

fn one() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
struct FakeState {
    state: BackendState,
    position: u64,
}

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<FakeState>>);

impl Backend for Fake {
    fn open(&self, _uri: &str) {
        let mut s = self.0.borrow_mut();
        s.position = 0;
        s.state = BackendState::Playing;
    }
    fn play(&self) {
        self.0.borrow_mut().state = BackendState::Playing;
    }
    fn pause(&self) {
        self.0.borrow_mut().state = BackendState::Paused;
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
        180_000
    }
    fn set_volume(&self, _volume: f32) {}
}

fn track(id: i64, path: &str) -> Track {
    Track {
        id,
        uri: format!("content://media/external/audio/media/{id}"),
        path: path.into(),
        name: path.rsplit('/').next().unwrap().into(),
        mime: "audio/flac".into(),
        title: format!("Track {id}"),
        duration_ms: 180_000,
        ..Track::default()
    }
}

fn tracks() -> Vec<Track> {
    vec![track(1, "Music/A/1.flac"), track(2, "Music/A/2.flac")]
}

/// The fake as device `b`, Konrul's devices known (`a` named), the receiver and the trust fresh (no device allowed
/// or refused), Tını in front, its texts in English.
fn setup(test: &str) -> (&'static fake_relay::FakeRelay, Player) {
    let fake = fake_relay::install();
    fake.as_device("b");
    relay::forget();
    receiver::reset();
    receiver::start();
    trust::reset();
    trust::set_in_front(true);
    settings::change(|s| s.language = Language::English);
    let device = |id: &str, name: &str| Device {
        id: id.into(),
        name: name.into(),
        platform: "android".into(),
        online: true,
        takes_fling: false,
    };
    set_konrul_state(KonrulState::Ready(vec![device("a", "Kasım's phone"), device("b", "Desk")]));
    tini::library::install_library(Library::new(tracks()));
    let root = std::env::temp_dir().join(format!("tini-trust-test-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (data, cache): (PathBuf, PathBuf) = (root.join("data"), root.join("cache"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&cache).unwrap();
    let p = Player::with_backend(Box::new(Fake::default()), data, cache);
    p.library_reloaded(Arc::new(Library::new(tracks())));
    (fake, p)
}

fn sent(fake: &fake_relay::FakeRelay) -> Vec<(String, Message)> {
    fake.calls("apps.send")
        .iter()
        .map(|c| (c.at("params").at("device").str().unwrap().to_string(), decode(&c.at("params").at("body")).expect("a message")))
        .collect()
}

/// Waits (up to 5 s) until this device has sent `n` messages.
fn wait_sent(fake: &fake_relay::FakeRelay, n: usize) -> Vec<(String, Message)> {
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        let s = sent(fake);
        if s.len() >= n {
            return s;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    sent(fake)
}

fn ok() -> Message {
    Message::Ack(Ack { ok: true, pending: false, error: None })
}

fn pending() -> Message {
    Message::Ack(Ack { ok: false, pending: true, error: None })
}

fn refused() -> Message {
    Message::Ack(Ack { ok: false, pending: false, error: Some("refused".into()) })
}

fn play() -> Message {
    Message::Play(Play {
        paths: vec!["/storage/emulated/0/Music/A/1.flac".into(), "/storage/emulated/0/Music/A/2.flac".into()],
        index: 1,
        position_ms: 0,
        playing: true,
        shuffle: false,
        repeat: "off".into(),
        ..Default::default()
    })
}

/// The one question being asked: its id, after checking it is `a`'s.
fn the_question() -> u64 {
    let q = trust::questions();
    assert_eq!(q.len(), 1, "one question");
    assert_eq!(q[0].device, "a");
    assert_eq!(q[0].name, "Kasım's phone");
    q[0].id
}

#[test]
fn first_play_asks_and_acks_pending() {
    let _one = one();
    let (fake, p) = setup("first");
    receiver::handle("a", play());
    assert_eq!(sent(fake), vec![("a".to_string(), pending())]);
    assert_eq!(receiver::controller(), None);
    let id = the_question();
    // (in front: the dialog asks, no notification)
    assert!(fake.world().asks.is_empty());

    // (the same device again while it is asked: one question)
    receiver::handle("a", play());
    assert_eq!(trust::questions().len(), 1);

    trust::answered(id, "a", true);
    let s = wait_sent(fake, 3);
    assert_eq!(s.last(), Some(&("a".to_string(), ok())));
    assert!(trust::questions().is_empty());
    assert_eq!(trust::allowed(), vec!["a".to_string()]);
    assert_eq!(receiver::controller().as_deref(), Some("a"));
    receiver::send_all(receiver::apply(&p));
    assert_eq!(p.queue_ids(), vec![1, 2]);
    assert_eq!(p.current().map(|t| t.id), Some(2));
    assert!(p.is_playing());
}

#[test]
fn refuse_acks_refused_and_is_remembered() {
    let _one = one();
    let (fake, p) = setup("refuse");
    receiver::handle("a", play());
    let id = the_question();
    trust::answered(id, "a", false);
    let s = wait_sent(fake, 2);
    assert_eq!(s, vec![("a".to_string(), pending()), ("a".to_string(), refused())]);
    assert_eq!(trust::refused(), vec!["a".to_string()]);
    assert!(trust::allowed().is_empty());
    assert_eq!(receiver::controller(), None);

    // (asked again: refused at once, no new question)
    receiver::handle("a", play());
    assert_eq!(sent(fake).last(), Some(&("a".to_string(), refused())));
    assert!(trust::questions().is_empty());
    receiver::send_all(receiver::apply(&p));
    assert!(p.queue_ids().is_empty());
}

#[test]
fn known_device_is_not_asked() {
    let _one = one();
    let (fake, p) = setup("known");
    trust::remember("a", true);
    receiver::handle("a", play());
    assert_eq!(sent(fake), vec![("a".to_string(), ok())]);
    assert!(trust::questions().is_empty());
    assert!(fake.world().asks.is_empty());
    receiver::send_all(receiver::apply(&p));
    assert_eq!(p.queue_ids(), vec![1, 2]);
}

#[test]
fn late_allow_is_remembered_only() {
    let _one = one();
    let (fake, p) = setup("late");
    receiver::handle("a", play());
    let id = the_question();
    // (61 s later: the controller has given up)
    trust::age(Duration::from_secs(61));
    trust::answered(id, "a", true);
    assert_eq!(trust::allowed(), vec!["a".to_string()]);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(sent(fake), vec![("a".to_string(), pending())]);
    assert_eq!(receiver::controller(), None);
    receiver::send_all(receiver::apply(&p));
    assert!(p.queue_ids().is_empty());

    // (the next play is let in at once)
    receiver::handle("a", play());
    assert_eq!(sent(fake).last(), Some(&("a".to_string(), ok())));
    assert!(trust::questions().is_empty());
}

#[test]
fn removing_from_settings_asks_again() {
    let _one = one();
    let (fake, _p) = setup("removing");
    trust::remember("a", false);
    receiver::handle("a", play());
    assert_eq!(sent(fake), vec![("a".to_string(), refused())]);
    trust::forget("a");
    assert!(trust::refused().is_empty());
    receiver::handle("a", play());
    assert_eq!(sent(fake).last(), Some(&("a".to_string(), pending())));
    the_question();

    // (an allowed one too)
    trust::reset();
    trust::remember("a", true);
    trust::forget("a");
    assert!(trust::allowed().is_empty());
    receiver::handle("a", play());
    assert_eq!(sent(fake).last(), Some(&("a".to_string(), pending())));
    the_question();
}

#[test]
fn background_asks_by_notification() {
    let _one = one();
    let (fake, p) = setup("background");
    trust::set_in_front(false);
    receiver::handle("a", play());
    assert_eq!(sent(fake), vec![("a".to_string(), pending())]);
    let id = the_question();
    let asks = fake.world().asks.clone();
    assert_eq!(
        asks,
        vec![(id, "a".to_string(), "Kasım's phone wants to control Tını on this device.".to_string(), "Allow".to_string(), "Refuse".to_string())]
    );

    // (the notification's Allow: played, the notification gone)
    trust::answered(id, "a", true);
    let s = wait_sent(fake, 2);
    assert_eq!(s.last(), Some(&("a".to_string(), ok())));
    assert_eq!(fake.world().unasks, vec![id]);
    receiver::send_all(receiver::apply(&p));
    assert_eq!(p.queue_ids(), vec![1, 2]);

    // (an answer to a question already answered: nothing)
    trust::answered(id, "a", false);
    assert_eq!(trust::allowed(), vec!["a".to_string()]);
    assert!(trust::refused().is_empty());
}

#[test]
fn an_old_or_mismatched_answer_changes_nothing() {
    let _one = one();
    let (fake, p) = setup("stale");
    trust::set_in_front(false);
    // (device c asks while Tını is away: its notification stays after the process goes)
    receiver::handle("c", play());
    let stale = trust::questions()[0].id;
    // (a new run: a's question is a new one, its id not the old one's)
    trust::restart();
    receiver::reset();
    receiver::handle("a", play());
    let id = the_question();
    assert_ne!(id, stale);
    let asks = fake.world().asks.clone();
    assert_eq!(asks.last().map(|a| (a.0, a.1.clone())), Some((id, "a".to_string())));

    // (the old notification's Allow, with its own device or with a's: nothing)
    trust::answered(stale, "c", true);
    trust::answered(stale, "a", true);
    // (the right id with another device: nothing)
    trust::answered(id, "c", true);
    assert!(trust::allowed().is_empty());
    assert!(trust::refused().is_empty());
    assert_eq!(trust::questions().len(), 1);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(receiver::controller(), None);

    // (the right one still answers)
    trust::answered(id, "a", true);
    let s = wait_sent(fake, 3);
    assert_eq!(s.last(), Some(&("a".to_string(), ok())));
    assert_eq!(trust::allowed(), vec!["a".to_string()]);
    receiver::send_all(receiver::apply(&p));
    assert_eq!(p.queue_ids(), vec![1, 2]);
}

#[test]
fn pending_goes_out_before_the_name_is_asked() {
    let _one = one();
    let (fake, _p) = setup("cold");
    // (a phone just started by Konrul: its devices not read yet, so the question's name is asked of Konrul)
    set_konrul_state(KonrulState::Unknown);
    receiver::handle("a", play());
    let calls = fake.world().calls.clone();
    let at = |method: &str| calls.iter().position(|c| c.at("method").str() == Some(method));
    let (ack, devices) = (at("apps.send"), at("devices"));
    assert!(ack.is_some() && devices.is_some(), "{calls:?}");
    assert!(ack < devices, "the controller isn't kept waiting for the name");
    assert_eq!(sent(fake), vec![("a".to_string(), pending())]);
    // (asked all the same, by the id while Konrul doesn't say the name)
    assert_eq!(trust::questions().len(), 1);
}
