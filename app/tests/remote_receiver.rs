//! The receiver: what another device's Tını sends this one, against a fake Konrul (`support/fake_relay.rs`). This
//! process is device `b`; the controllers are `a` (and `c`). Messages are handed to the receiver directly (as the relay's
//! thread would); what it does to the player is applied to a player of the test's own with a fake backend, and what it
//! answers is read from the fake's `apps.send` calls. The tests share the process's receiver: one at a time.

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
use tini::remote::receiver;
use tini::remote::relay::{self, Incoming};
use tini_konrul::{Ack, Action, Bye, Control, Item, Message, Play, Side, decode, remote_id};
use tini_library::{Library, Repeat, Track};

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
    volume: f32,
}

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<FakeState>>);

impl Fake {
    fn opens(&self) -> Vec<String> {
        self.0.borrow().opens.clone()
    }
    fn state(&self) -> BackendState {
        self.0.borrow().state.clone()
    }
}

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
    fn set_volume(&self, volume: f32) {
        self.0.borrow_mut().volume = volume;
    }
}

/// This device's track `id`, at `path` in its library (the platform's form: Android's library-relative one).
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
    vec![track(1, "Music/A/1.flac"), track(2, "Music/A/2.flac"), track(3, "Music/B/3.flac")]
}

/// The fake as device `b`, the receiver fresh, this library both the app's and the test's player's.
fn setup(test: &str) -> (&'static fake_relay::FakeRelay, Player, Fake) {
    let fake = fake_relay::install();
    fake.as_device("b");
    fake.world().devices.insert("c".into(), fake_relay::Device { paired: true, online: true, tini: true, running: true, ..Default::default() });
    relay::forget();
    receiver::reset();
    // (the controllers allowed already: the asking is remote_trust.rs's)
    tini::remote::trust::reset();
    tini::remote::trust::remember("a", true);
    tini::remote::trust::remember("c", true);
    tini::library::install_library(Library::new(tracks()));
    let root = std::env::temp_dir().join(format!("tini-receiver-test-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (data, cache): (PathBuf, PathBuf) = (root.join("data"), root.join("cache"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&cache).unwrap();
    let backend = Fake::default();
    let p = Player::with_backend(Box::new(backend.clone()), data, cache);
    p.library_reloaded(Arc::new(Library::new(tracks())));
    (fake, p, backend)
}

/// What this device sent so far, to whom.
fn sent(fake: &fake_relay::FakeRelay) -> Vec<(String, Message)> {
    fake.calls("apps.send")
        .iter()
        .map(|c| (c.at("params").at("device").str().unwrap().to_string(), decode(&c.at("params").at("body")).expect("a message")))
        .collect()
}

fn ok() -> Message {
    Message::Ack(Ack { ok: true, pending: false, error: None })
}

fn error(code: &str) -> Message {
    Message::Ack(Ack { ok: false, pending: false, error: Some(code.into()) })
}

/// A `play` of `paths`, as Konrul's `media.list` gives them on an Android device (absolute).
fn play(paths: &[&str], index: usize, position_ms: u64) -> Message {
    Message::Play(Play {
        paths: paths.iter().map(|p| format!("/storage/emulated/0/{p}")).collect(),
        index,
        position_ms,
        playing: true,
        shuffle: false,
        repeat: "all".into(),
        ..Default::default()
    })
}

fn control(action: Action, position_ms: Option<u64>, volume: Option<f32>) -> Message {
    Message::Control(Control { action, position_ms, volume })
}

/// Applies what the receiver asked of the player, sending what that answers.
fn apply(p: &Player) {
    receiver::send_all(receiver::apply(p));
}

#[test]
fn play_resolves_paths_and_plays() {
    let _one = one();
    let (fake, p, backend) = setup("plays");
    receiver::handle("a", play(&["Music/A/1.flac", "Music/B/3.flac"], 1, 42_000));
    assert_eq!(sent(fake), vec![("a".to_string(), ok())]);
    assert_eq!(receiver::controller().as_deref(), Some("a"));
    apply(&p);
    assert_eq!(p.queue_ids(), vec![1, 3]);
    assert_eq!(p.current_index(), Some(1));
    assert_eq!(p.position_ms(), 42_000);
    assert!(p.is_playing());
    assert_eq!(p.repeat(), Repeat::All);
    assert_eq!(backend.opens().len(), 1);
}

#[test]
fn files_of_other_devices_are_streamed_from_them() {
    let _one = one();
    let (fake, p, _) = setup("streamed");
    let mine = "/storage/emulated/0/Music/A/1.flac";
    let theirs = "/home/u/Music/far.flac";
    let third = "/storage/emulated/0/Music/third.flac";
    let item = |owner: &str, title: &str| Item { owner: owner.into(), title: title.into(), duration_ms: LENGTH, sample_rate: 44_100, bits_per_sample: 16, bitrate: 842, ..Default::default() };
    // (its own song, the controller's, a third device's: the last two streamed through Konrul)
    receiver::handle("a", Message::Play(Play {
        paths: vec![mine.into(), theirs.into(), third.into()],
        index: 1,
        playing: true,
        repeat: "off".into(),
        tracks: vec![item("", ""), item("controller", "Far"), item("c", "Third")],
        ..Default::default()
    }));
    assert_eq!(sent(fake), vec![("a".to_string(), ok())]);
    apply(&p);
    assert_eq!(p.queue_ids(), vec![1, remote_id("a", theirs), remote_id("c", third)]);
    assert_eq!(p.current().map(|t| t.title), Some("Far".to_string()));
    // (its sound shown as the controller's library tells it)
    assert_eq!(p.current().map(|t| (t.sample_rate, t.bits_per_sample, t.bitrate)), Some((44_100, 16, 842)));
    let asked = p.pending_stream().expect("a stream asked for");
    assert_eq!((asked.device.as_str(), asked.path.as_str()), ("a", theirs));
    // (its state says whose file plays, the controller's by that name)
    let Some((_, Message::State(s))) = receiver::tick(&p, Instant::now()) else { panic!("a state") };
    assert_eq!((s.owner.as_str(), s.path.as_str(), s.title.as_str()), ("controller", theirs, "Far"));
    p.next();
    let Some((_, Message::State(s))) = receiver::tick(&p, Instant::now() + Duration::from_secs(1)) else { panic!("a state") };
    assert_eq!((s.owner.as_str(), s.path.as_str()), ("c", third));
}

#[test]
fn a_streamed_song_taken_back_says_it_is_the_controllers_and_stops() {
    let _one = one();
    let (fake, p, _) = setup("streamed-back");
    let theirs = "/home/u/Music/far.flac";
    let item = Item { owner: "controller".into(), title: "Far".into(), duration_ms: LENGTH, ..Default::default() };
    receiver::handle("a", Message::Play(Play { paths: vec![theirs.into()], playing: true, repeat: "off".into(), tracks: vec![item], ..Default::default() }));
    apply(&p);
    if let Some(r) = p.pending_stream() {
        p.stream_ready(r.generation, Ok("http://127.0.0.1/stream".into()));
    }
    assert!(p.is_playing());
    let n = sent(fake).len();
    receiver::handle("a", Message::TakeBack);
    apply(&p);
    let s = sent(fake);
    let last = s[n..].iter().find_map(|(d, m)| match m { Message::State(st) if d == "a" => Some(st.clone()), _ => None }).expect("its last state");
    assert_eq!((last.owner.as_str(), last.path.as_str()), ("controller", theirs));
    assert!(!p.is_playing(), "it stops here");
    assert_eq!(receiver::controller(), None);
}

#[test]
fn desktop_paths_resolve_too() {
    let _one = one();
    let (fake, p, _) = setup("desktop");
    // (a desktop library: canonical paths without their leading "/", and Konrul's absolute ones)
    let lib = vec![track(7, "home/u/Music/x.flac"), track(8, "home/u/Music/y.flac")];
    tini::library::install_library(Library::new(lib.clone()));
    p.library_reloaded(Arc::new(Library::new(lib)));
    let m = Message::Play(Play {
        paths: vec!["/home/u/Music/x.flac".into(), "/home/u/Music/y.flac".into()],
        index: 0,
        position_ms: 0,
        playing: true,
        shuffle: false,
        repeat: "off".into(),
        ..Default::default()
    });
    receiver::handle("a", m);
    assert_eq!(sent(fake), vec![("a".to_string(), ok())]);
    apply(&p);
    assert_eq!(p.queue_ids(), vec![7, 8]);
}

#[test]
fn partly_missing_queue_plays_the_rest() {
    let _one = one();
    let (fake, p, _) = setup("partly");
    receiver::handle("a", play(&["Music/A/1.flac", "Music/gone.flac", "Music/A/2.flac", "Music/B/3.flac"], 2, 5_000));
    assert_eq!(sent(fake), vec![("a".to_string(), ok())]);
    apply(&p);
    assert_eq!(p.queue_ids(), vec![1, 2, 3]);
    // (the start track is there: it starts it, where asked)
    assert_eq!(p.current().map(|t| t.id), Some(2));
    assert_eq!(p.position_ms(), 5_000);

    // (the start track itself missing: the next one there, from its start)
    receiver::handle("a", play(&["Music/A/1.flac", "Music/gone.flac", "Music/B/3.flac"], 1, 5_000));
    apply(&p);
    assert_eq!(p.queue_ids(), vec![1, 3]);
    assert_eq!(p.current().map(|t| t.id), Some(3));
    assert_eq!(p.position_ms(), 0);
}

#[test]
fn all_missing_acks_missing() {
    let _one = one();
    let (fake, p, backend) = setup("missing");
    receiver::handle("a", play(&["Music/gone.flac", "Music/none.flac"], 0, 0));
    assert_eq!(sent(fake), vec![("a".to_string(), error("missing"))]);
    assert_eq!(receiver::controller(), None);
    apply(&p);
    assert!(p.queue_ids().is_empty());
    assert!(backend.opens().is_empty());
}

#[test]
fn controls_drive_the_player() {
    let _one = one();
    let (_fake, p, backend) = setup("controls");
    receiver::handle("a", play(&["Music/A/1.flac", "Music/A/2.flac", "Music/B/3.flac"], 0, 0));
    apply(&p);
    receiver::handle("a", control(Action::Pause, None, None));
    apply(&p);
    assert!(!p.is_playing());
    assert_eq!(backend.state(), BackendState::Paused);
    receiver::handle("a", control(Action::Play, None, None));
    apply(&p);
    assert!(p.is_playing());
    receiver::handle("a", control(Action::Next, None, None));
    apply(&p);
    assert_eq!(p.current().map(|t| t.id), Some(2));
    receiver::handle("a", control(Action::Previous, None, None));
    apply(&p);
    assert_eq!(p.current().map(|t| t.id), Some(1));
    receiver::handle("a", control(Action::Seek, Some(61_000), None));
    apply(&p);
    assert_eq!(p.position_ms(), 61_000);
    receiver::handle("a", control(Action::Volume, None, Some(0.25)));
    apply(&p);
    assert_eq!(p.volume(), 0.25);
    assert_eq!(backend.0.borrow().volume, 0.25);

    // (another device's controls, not its controller's: ignored)
    receiver::handle("c", control(Action::Pause, None, None));
    apply(&p);
    assert!(p.is_playing());
}

#[test]
fn state_is_sent_on_change_and_every_5s() {
    let _one = one();
    let (fake, p, _) = setup("state");
    let t0 = Instant::now();
    // (no controller: nothing is sent)
    assert_eq!(receiver::tick(&p, t0), None);
    receiver::handle("a", play(&["Music/A/1.flac", "Music/A/2.flac"], 0, 0));
    apply(&p);
    let states = |fake: &fake_relay::FakeRelay| sent(fake).into_iter().filter(|(_, m)| matches!(m, Message::State(_))).count();
    let first = receiver::tick(&p, t0).expect("a first state");
    assert_eq!(first.0, "a");
    let Message::State(s) = &first.1 else { panic!("a state") };
    assert_eq!(s.path, "/storage/emulated/0/Music/A/1.flac");
    assert_eq!((s.title.as_str(), s.artist.as_str(), s.album.as_str()), ("Track 1", "Artist", "Album"));
    assert_eq!((s.duration_ms, s.playing, s.volume), (LENGTH, true, 1.0));
    receiver::send_all(vec![first]);
    assert_eq!(states(fake), 1);
    // (nothing changed, under 5 s: nothing)
    assert_eq!(receiver::tick(&p, t0 + Duration::from_secs(4)), None);
    // (5 s on, playing: again)
    assert!(receiver::tick(&p, t0 + Duration::from_secs(5)).is_some());
    // (a change: at once)
    p.next();
    let Some((_, Message::State(s))) = receiver::tick(&p, t0 + Duration::from_millis(5_100)) else { panic!("a state") };
    assert_eq!(s.path, "/storage/emulated/0/Music/A/2.flac");
    // (paused: every 15 s)
    p.toggle();
    let Some((_, Message::State(s))) = receiver::tick(&p, t0 + Duration::from_millis(5_200)) else { panic!("a state") };
    assert!(!s.playing);
    assert_eq!(receiver::tick(&p, t0 + Duration::from_secs(15)), None);
    assert!(receiver::tick(&p, t0 + Duration::from_millis(20_200)).is_some());
}

#[test]
fn second_controller_replaces_first() {
    let _one = one();
    let (fake, p, _) = setup("second");
    receiver::handle("a", play(&["Music/A/1.flac"], 0, 0));
    apply(&p);
    receiver::handle("c", play(&["Music/B/3.flac"], 0, 0));
    assert_eq!(
        sent(fake),
        vec![("a".to_string(), ok()), ("a".to_string(), Bye::from(Side::Receiver)), ("c".to_string(), ok())]
    );
    assert_eq!(receiver::controller().as_deref(), Some("c"));
    apply(&p);
    assert_eq!(p.queue_ids(), vec![3]);
    // (the first one's controls no longer count)
    receiver::handle("a", control(Action::Pause, None, None));
    apply(&p);
    assert!(p.is_playing());
    let Some((to, _)) = receiver::tick(&p, Instant::now()) else { panic!("a state") };
    assert_eq!(to, "c");
}

#[test]
fn take_back_sends_final_state_and_stops() {
    let _one = one();
    let (fake, p, backend) = setup("take-back");
    receiver::handle("a", play(&["Music/A/1.flac", "Music/A/2.flac"], 1, 30_000));
    apply(&p);
    receiver::handle("a", Message::TakeBack);
    assert_eq!(receiver::controller(), None);
    apply(&p);
    let last = sent(fake).pop().expect("a final state");
    assert_eq!(last.0, "a");
    let Message::State(s) = last.1 else { panic!("a state, not {:?}", last.1) };
    assert_eq!((s.path.as_str(), s.position_ms, s.playing), ("/storage/emulated/0/Music/A/2.flac", 30_000, true));
    assert!(!p.is_playing());
    assert_eq!(backend.state(), BackendState::Paused);
    // (no controller: no more states)
    assert_eq!(receiver::tick(&p, Instant::now() + Duration::from_secs(60)), None);
}

#[test]
fn bye_from_the_controller_lets_it_go() {
    let _one = one();
    let (_fake, p, _) = setup("bye");
    receiver::handle("a", play(&["Music/A/1.flac"], 0, 0));
    apply(&p);
    receiver::handle("c", Bye::from(Side::Controller));
    assert_eq!(receiver::controller().as_deref(), Some("a"));
    receiver::handle("a", Bye::from(Side::Controller));
    assert_eq!(receiver::controller(), None);
    apply(&p);
    // (this device's own queue back, paused: it had none)
    assert!(p.queue_ids().is_empty());
    assert!(!p.is_playing());
}

#[test]
fn stale_messages_are_dropped() {
    let _one = one();
    let (fake, p, _) = setup("stale");
    let old = Instant::now().checked_sub(Duration::from_secs(31)).expect("a clock 31 s old");
    receiver::receive(Incoming { device: "a".into(), message: play(&["Music/A/1.flac"], 0, 0), received: old });
    assert!(sent(fake).is_empty());
    apply(&p);
    assert!(p.queue_ids().is_empty());
    receiver::receive(Incoming { device: "a".into(), message: play(&["Music/A/1.flac"], 0, 0), received: Instant::now() });
    assert_eq!(sent(fake), vec![("a".to_string(), ok())]);
}

/// The test's player's saved queue (`queue.txt`).
fn saved_queue(test: &str) -> String {
    let root = std::env::temp_dir().join(format!("tini-receiver-test-{}-{test}", std::process::id()));
    std::fs::read_to_string(root.join("data").join("queue.txt")).unwrap_or_default()
}

#[test]
fn volume_is_restored_when_the_controller_leaves() {
    let _one = one();
    let (_fake, p, backend) = setup("volume");
    p.set_volume(0.8);
    receiver::handle("a", play(&["Music/A/1.flac"], 0, 0));
    apply(&p);
    receiver::handle("a", control(Action::Volume, None, Some(0.1)));
    apply(&p);
    assert_eq!(p.volume(), 0.1);
    // (another controller takes over: from this device's own volume)
    receiver::handle("c", play(&["Music/B/3.flac"], 0, 0));
    apply(&p);
    assert_eq!(p.volume(), 0.8);
    receiver::handle("c", control(Action::Volume, None, Some(0.3)));
    apply(&p);
    receiver::handle("c", Bye::from(Side::Controller));
    apply(&p);
    assert_eq!(p.volume(), 0.8);
    assert_eq!(backend.0.borrow().volume, 0.8);
    // (take_back too)
    receiver::handle("a", play(&["Music/A/1.flac"], 0, 0));
    apply(&p);
    receiver::handle("a", control(Action::Volume, None, Some(0.2)));
    apply(&p);
    receiver::handle("a", Message::TakeBack);
    apply(&p);
    assert_eq!(p.volume(), 0.8);
}

#[test]
fn own_queue_comes_back_paused() {
    let _one = one();
    let (_fake, p, _) = setup("own-queue");
    p.set_repeat(Repeat::One);
    p.play_list(vec![2, 3], 1);
    p.seek(10_000);
    receiver::handle("a", play(&["Music/A/1.flac"], 0, 0));
    apply(&p);
    assert_eq!(p.queue_ids(), vec![1]);
    // (the controller's queue never overwrites this device's own saved one)
    p.save();
    let saved = saved_queue("own-queue");
    assert!(saved.contains("id 2\nid 3\n") && saved.contains("position 10000"), "{saved}");
    receiver::handle("a", Message::TakeBack);
    apply(&p);
    assert_eq!(p.queue_ids(), vec![2, 3]);
    assert_eq!(p.current_index(), Some(1));
    assert_eq!(p.position_ms(), 10_000);
    assert_eq!(p.repeat(), Repeat::One);
    assert!(!p.is_playing());

    // (bye too; and saving works again afterwards)
    receiver::handle("c", play(&["Music/B/3.flac"], 0, 0));
    apply(&p);
    receiver::handle("c", Bye::from(Side::Controller));
    apply(&p);
    assert_eq!(p.queue_ids(), vec![2, 3]);
    assert!(!p.is_playing());
    p.jump(0);
    p.save();
    assert!(saved_queue("own-queue").contains("current 0"));
}

#[test]
fn nothing_of_its_own_ends_with_nothing() {
    let _one = one();
    let (_fake, p, _) = setup("nothing");
    receiver::handle("a", play(&["Music/A/1.flac"], 0, 0));
    apply(&p);
    receiver::handle("a", Bye::from(Side::Controller));
    apply(&p);
    assert!(p.queue_ids().is_empty());
    assert!(!p.is_playing());
}

#[test]
fn unpaired_controller_ends_the_session() {
    let _one = one();
    let (fake, p, _) = setup("unpaired");
    p.set_volume(0.7);
    p.play_list(vec![2], 0);
    receiver::handle("a", play(&["Music/A/1.flac"], 0, 0));
    apply(&p);
    receiver::handle("a", control(Action::Volume, None, Some(0.1)));
    apply(&p);
    fake.world().devices.get_mut("a").unwrap().paired = false;
    receiver::send_all(receiver::tick(&p, Instant::now()).into_iter().collect());
    assert_eq!(receiver::controller(), None);
    apply(&p);
    assert_eq!(p.volume(), 0.7);
    assert_eq!(p.queue_ids(), vec![2]);
    assert!(!p.is_playing());
}

/// The states this device tried to send so far.
fn state_sends(fake: &fake_relay::FakeRelay) -> usize {
    fake.calls("apps.send").iter().filter(|c| c.at("params").at("body").at("type").str() == Some("state")).count()
}

#[test]
fn locked_controller_keeps_the_music_playing() {
    let _one = one();
    let (fake, p, _) = setup("locked");
    p.play_list(vec![2], 0);
    receiver::handle("a", play(&["Music/A/1.flac", "Music/A/2.flac"], 0, 0));
    apply(&p);
    // (a's phone locked: Konrul says its Tını isn't running, for 2 minutes; offline and timeouts alike)
    fake.world().devices.get_mut("a").unwrap().running = false;
    let t0 = Instant::now();
    for s in 0..120 {
        if s == 60 {
            fake.world().send_error = Some("timeout".into());
        }
        if s == 90 {
            fake.world().send_error = None;
            fake.world().devices.get_mut("a").unwrap().online = false;
        }
        if s == 35 {
            // (a change here doesn't hurry the next try)
            p.next();
        }
        receiver::send_all(receiver::tick(&p, t0 + Duration::from_secs(s)).into_iter().collect());
        apply(&p);
    }
    // (tried every 15 s, not every 5 s or on each change)
    assert_eq!(state_sends(fake), 8);
    assert_eq!(receiver::controller().as_deref(), Some("a"));
    assert!(p.is_playing());
    assert_eq!(p.queue_ids(), vec![1, 2]);
    assert!(p.is_lent());
    // (back: the next try gets through, and the states come as before)
    {
        let mut w = fake.world();
        let a = w.devices.get_mut("a").unwrap();
        a.online = true;
        a.running = true;
    }
    assert!(receiver::tick(&p, t0 + Duration::from_secs(119)).is_none());
    receiver::send_all(receiver::tick(&p, t0 + Duration::from_secs(120)).into_iter().collect());
    assert_eq!(state_sends(fake), 9);
    assert!(receiver::tick(&p, t0 + Duration::from_secs(125)).is_some());
}

#[test]
fn a_message_from_the_controller_ends_the_backing_off() {
    let _one = one();
    let (fake, p, _) = setup("backoff");
    receiver::handle("a", play(&["Music/A/1.flac"], 0, 0));
    apply(&p);
    fake.world().devices.get_mut("a").unwrap().running = false;
    let t0 = Instant::now();
    receiver::send_all(receiver::tick(&p, t0).into_iter().collect());
    assert!(receiver::tick(&p, t0 + Duration::from_secs(6)).is_none());
    fake.world().devices.get_mut("a").unwrap().running = true;
    // (it speaks: a state at once)
    receiver::handle("a", control(Action::Seek, Some(1_000), None));
    apply(&p);
    assert!(receiver::tick(&p, t0 + Duration::from_secs(7)).is_some());
}

#[test]
fn absolute_paths_tell_volumes_apart() {
    let _one = one();
    let (fake, p, _) = setup("volumes");
    // (the same relative path on the phone's storage and on an SD card)
    let lib = vec![track(1, "Music/x.flac"), track(9, "Music/x.flac"), track(5, "Music/y.flac")];
    tini::library::install_library(Library::new(lib.clone()));
    p.library_reloaded(Arc::new(Library::new(lib)));
    fake.world().audio_paths = vec![
        (1, "/storage/emulated/0/Music/x.flac".into()),
        (9, "/storage/1A2B-3C4D/Music/x.flac".into()),
        (5, "/storage/1A2B-3C4D/Music/y.flac".into()),
    ];
    let m = Message::Play(Play {
        paths: vec!["/storage/1A2B-3C4D/Music/x.flac".into()],
        index: 0,
        position_ms: 0,
        playing: true,
        shuffle: false,
        repeat: "off".into(),
        ..Default::default()
    });
    receiver::handle("a", m);
    apply(&p);
    assert_eq!(p.queue_ids(), vec![9]);
    // (a song changed here, not sent by the controller: its state names it by its own absolute path)
    p.play_list(vec![5], 0);
    let Some((_, Message::State(s))) = receiver::tick(&p, Instant::now()) else { panic!("a state") };
    assert_eq!(s.path, "/storage/1A2B-3C4D/Music/y.flac");
}

/// What this device sent so far, once there are `n` messages (some go out on a thread of their own); fails after 3 s.
fn sent_at_least(fake: &fake_relay::FakeRelay, n: usize) -> Vec<(String, Message)> {
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        let s = sent(fake);
        if s.len() >= n || Instant::now() > until {
            return s;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn removing_the_controlling_device_ends_its_session() {
    let _one = one();
    let (fake, p, _) = setup("removed");
    p.set_volume(0.6);
    p.play_list(vec![2, 3], 1);
    receiver::handle("a", play(&["Music/A/1.flac"], 0, 0));
    apply(&p);
    receiver::handle("a", control(Action::Volume, None, Some(0.2)));
    apply(&p);
    // (another device removed: nothing ends)
    tini::remote::trust::forget("c");
    assert_eq!(receiver::controller().as_deref(), Some("a"));
    // (the person here removes a, the device controlling this Tını now, in the settings)
    tini::remote::trust::forget("a");
    assert_eq!(receiver::controller(), None);
    assert_eq!(fake.world().serving.last(), Some(&false), "the playing service stopped");
    let s = sent_at_least(fake, 2);
    assert_eq!(s.last(), Some(&("a".to_string(), Bye::from(Side::Receiver))));
    apply(&p);
    assert_eq!(p.queue_ids(), vec![2, 3]);
    assert_eq!(p.volume(), 0.6);
    assert!(!p.is_playing());
    assert!(!p.is_lent());
    // (its controls no longer count)
    receiver::handle("a", control(Action::Play, None, None));
    apply(&p);
    assert!(!p.is_playing());
    assert!(!receiver::busy());
}

/// Ticks the receiver each second from `from` to `to` (s after `t0`), sending and applying what it asks.
fn run(p: &Player, t0: Instant, from: u64, to: u64) {
    for s in from..=to {
        receiver::send_all(receiver::tick(p, t0 + Duration::from_secs(s)).into_iter().collect());
        apply(p);
    }
}

#[test]
fn a_silent_controller_ends_the_session_once_the_music_stops() {
    let _one = one();
    let (fake, p, _) = setup("idle");
    // (a minute here for the 10 minutes)
    receiver::set_idle_end(Some(Duration::from_secs(60)));
    p.set_volume(0.7);
    p.play_list(vec![2], 0);
    receiver::handle("a", play(&["Music/A/1.flac", "Music/A/2.flac"], 0, 0));
    apply(&p);
    receiver::handle("a", control(Action::Volume, None, Some(0.1)));
    apply(&p);
    // (the laptop closed: nothing gets to it any more)
    fake.world().devices.get_mut("a").unwrap().running = false;
    let t0 = Instant::now();
    // (it plays: it keeps playing, however long)
    run(&p, t0, 0, 300);
    assert_eq!(receiver::controller().as_deref(), Some("a"));
    assert!(p.is_playing());
    // (paused: the clock starts now)
    p.toggle();
    run(&p, t0, 300, 359);
    assert_eq!(receiver::controller().as_deref(), Some("a"));
    assert!(p.is_lent());
    run(&p, t0, 360, 360);
    assert_eq!(receiver::controller(), None);
    assert_eq!(fake.world().serving.last(), Some(&false), "the playing service stopped");
    assert!(fake.calls("apps.send").last().is_some_and(|c| c.at("params").at("body").at("type").str() == Some("bye")), "a bye tried");
    assert_eq!(p.queue_ids(), vec![2]);
    assert_eq!(p.volume(), 0.7);
    assert!(!p.is_lent());
    assert!(!p.is_playing());
    assert!(!receiver::busy() && !tini::headless::pump_wanted(), "nothing left for the pump");
    receiver::set_idle_end(None);
}

#[test]
fn a_word_from_the_controller_or_a_state_that_gets_through_keeps_a_paused_session() {
    let _one = one();
    let (fake, p, _) = setup("idle-reset");
    receiver::set_idle_end(Some(Duration::from_secs(60)));
    receiver::handle("a", play(&["Music/A/1.flac"], 0, 0));
    apply(&p);
    p.toggle();
    let t0 = Instant::now();
    // (reachable: its states get through every 15 s, the session stays however long it is paused)
    run(&p, t0, 0, 300);
    assert_eq!(receiver::controller().as_deref(), Some("a"));
    // (unreachable from 300: the last state that got through was at 300)
    fake.world().devices.get_mut("a").unwrap().running = false;
    run(&p, t0, 301, 340);
    // (it speaks at 340: the clock starts again)
    receiver::handle("a", control(Action::Seek, Some(1_000), None));
    run(&p, t0, 340, 399);
    assert_eq!(receiver::controller().as_deref(), Some("a"));
    run(&p, t0, 400, 400);
    assert_eq!(receiver::controller(), None);
    receiver::set_idle_end(None);
}
