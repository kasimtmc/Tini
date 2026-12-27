//! The controller: this Tını handing another device's tracks to that device's own Tını and becoming its remote
//! control, against a fake Konrul (`support/fake_relay.rs`). This process is device `a`; the remote is `b` (`c` another
//! paired device with Tını, `d` one without). What `a` sends is read from the fake's `apps.send` calls; what `b`
//! answers is handed to the dispatcher directly (as the relay's thread would). Time is given to `tick`, so the
//! 10 s, 20 s and 60 s waits pass at once. The tests share the process's controller: one at a time.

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
use tini::player::{Backend, BackendState, Player, install_player, player};
use tini::remote::controller::{self, Notice, Output};
use tini::remote::relay::{self, Incoming};
use tini::remote::{dispatch, receiver, trust};
use tini::ui::shell::{Message as Shown, waiting_message};
use tini_konrul::{Ack, Action, Bye, Control, Device, Message, Play, RemoteTrack, Side, State, decode, remote_id};
use tini_library::{Library, Track};

const LENGTH: u64 = 200_000;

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
}

/// This device's own track `id`.
fn local(id: i64) -> Track {
    Track {
        id,
        uri: format!("file:///music/{id}.flac"),
        path: format!("music/{id}.flac"),
        name: format!("{id}.flac"),
        mime: "audio/flac".into(),
        title: format!("Local {id}"),
        duration_ms: LENGTH,
        ..Track::default()
    }
}

/// `device`'s track at `path` (its own path, as Konrul's `media.list` gives it).
fn remote(device: &str, path: &str) -> RemoteTrack {
    RemoteTrack {
        device: device.into(),
        item: path.into(),
        path: path.into(),
        name: path.rsplit('/').next().unwrap().into(),
        size: 1,
        title: format!("Remote {path}"),
        artist: "Artist".into(),
        album: "Album".into(),
        track: 1,
        duration_ms: LENGTH,
        ..Default::default()
    }
}

const X: &str = "/storage/emulated/0/Music/x.flac";
/// This device's tracks 1 and 2, as another device's Konrul streams them.
const L1: &str = "/music/1.flac";
const L2: &str = "/music/2.flac";
const Y: &str = "/home/c/Music/y.flac";
const Z: &str = "/storage/emulated/0/Music/z.flac";

/// The fake as device `a` (`c` paired with Tını, `d` paired without), the devices named, the controller fresh, a
/// player of the test's own installed as the app's.
fn setup(test: &str) -> (&'static fake_relay::FakeRelay, Fake) {
    // (an earlier test's sends done before the world is made anew)
    controller::settle();
    let fake = fake_relay::install();
    fake.as_device("a");
    {
        let mut w = fake.world();
        w.devices.insert("c".into(), fake_relay::Device { paired: true, online: true, tini: true, running: true, ..Default::default() });
        w.devices.insert("d".into(), fake_relay::Device { paired: true, online: true, tini: false, ..Default::default() });
    }
    relay::forget();
    controller::reset();
    receiver::reset();
    trust::reset();
    let device = |id: &str, name: &str| Device { id: id.into(), name: name.into(), platform: "android".into(), online: true, takes_fling: false };
    set_konrul_state(KonrulState::Ready(vec![device("b", "Phone"), device("c", "Tablet"), device("d", "Laptop")]));
    tini::library::install_library(Library::new(vec![local(1), local(2)]));
    let root = std::env::temp_dir().join(format!("tini-controller-test-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (data, cache): (PathBuf, PathBuf) = (root.join("data"), root.join("cache"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&cache).unwrap();
    let backend = Fake::default();
    let p = Player::with_backend(Box::new(backend.clone()), data, cache);
    p.library_reloaded(Arc::new(Library::new(vec![local(1), local(2)])));
    install_player(p);
    (fake, backend)
}

/// A mixed queue: a local track, `b`'s x, `c`'s y, `b`'s z, a local track; `start` current, playing, its stream
/// opened when it is another device's, at `position`.
fn mixed_queue(start: usize, position: u64) {
    let p = player();
    let known = vec![remote("b", X), remote("c", Y), remote("b", Z)];
    let ids = vec![1, remote_id("b", X), remote_id("c", Y), remote_id("b", Z), 2];
    p.know(known);
    p.play_list(ids, start);
    if let Some(r) = p.pending_stream() {
        p.stream_ready(r.generation, Ok("http://127.0.0.1/stream".into()));
    }
    p.seek(position);
    p.tick();
}

/// The mixed queue as `b` is sent it: every entry, `b`'s own by its path, the others' with who has them.
fn all_five() -> Vec<String> {
    vec![L1.into(), X.into(), Y.into(), Z.into(), L2.into()]
}

/// Who has each file of `p`, as `b` is told it.
fn owners(p: &Play) -> Vec<String> {
    p.tracks.iter().map(|t| t.owner.clone()).collect()
}

/// What this device sent so far, to whom.
fn sent(fake: &fake_relay::FakeRelay) -> Vec<(String, Message)> {
    controller::settle();
    fake.calls("apps.send")
        .iter()
        .map(|c| (c.at("params").at("device").str().unwrap().to_string(), decode(&c.at("params").at("body")).expect("a message")))
        .collect()
}

/// `message` from `device`, as the relay's thread hands it on.
fn from(device: &str, message: Message) {
    dispatch(Incoming { device: device.into(), message, received: Instant::now() });
}

fn ack_ok() -> Message {
    Message::Ack(Ack { ok: true, pending: false, error: None })
}

fn ack_error(code: &str) -> Message {
    Message::Ack(Ack { ok: false, pending: false, error: Some(code.into()) })
}

fn state(path: &str, position_ms: u64, playing: bool) -> Message {
    Message::State(State {
        path: path.into(),
        title: "Remote title".into(),
        artist: "Remote artist".into(),
        album: "Remote album".into(),
        duration_ms: LENGTH,
        position_ms,
        playing,
        volume: 0.8,
        at_ms: 1,
        ..Default::default()
    })
}

fn control(action: Action, position_ms: Option<u64>, volume: Option<f32>) -> Message {
    Message::Control(Control { action, position_ms, volume })
}

fn remote_output(lost: bool, pending: bool) -> impl Fn(&Output) -> bool {
    move |o| matches!(o, Output::Remote { device, lost: l, pending: p, .. } if device == "b" && *l == lost && *p == pending)
}

/// `b`'s z handed to `b` and accepted; what was sent is cleared from the count `sent` reads from.
fn remote_session(fake: &fake_relay::FakeRelay) -> usize {
    mixed_queue(3, 42_000);
    controller::choose(Some("b".into()));
    from("b", ack_ok());
    sent(fake).len()
}

#[test]
fn handoff_sends_the_whole_queue() {
    let _one = one();
    let (fake, _) = setup("handoff");
    mixed_queue(3, 42_000);
    assert!(player().is_playing());
    controller::choose(Some("b".into()));
    let s = sent(fake);
    let [(d, Message::Play(play))] = s.as_slice() else { panic!("{s:?}") };
    assert_eq!(d, "b");
    assert_eq!((play.paths.clone(), play.index, play.position_ms, play.playing), (all_five(), 3, 42_000, true));
    // (b's own by their paths; this device's and c's streamed by b from them)
    assert_eq!(owners(play), vec!["controller", "", "c", "", "controller"]);
    assert_eq!((play.tracks[0].title.as_str(), play.tracks[0].duration_ms), ("Local 1", LENGTH));
    assert_eq!((play.tracks[2].title.as_str(), play.tracks[2].artist.as_str()), (format!("Remote {Y}").as_str(), "Artist"));
    // (Tını opened there if it isn't running)
    assert_eq!(fake.calls("apps.send")[0].at("params").at("open"), json!(true));
    // (the local queue as it was, silent)
    let p = player();
    assert_eq!(p.queue_ids(), vec![1, remote_id("b", X), remote_id("c", Y), remote_id("b", Z), 2]);
    assert_eq!(p.current_index(), Some(3));
    assert!(!p.is_playing());
    assert!(remote_output(false, false)(&controller::output()));
}

#[test]
fn state_drives_now_playing() {
    let _one = one();
    let (fake, _) = setup("state");
    remote_session(fake);
    let before = Instant::now();
    from("b", state(Z, 10_000, true));
    let after = Instant::now();
    match controller::output() {
        Output::Remote { state: Some(s), lost: false, pending: false, .. } => assert_eq!(s.title, "Remote title"),
        other => panic!("{other:?}"),
    }
    let t = controller::current().expect("a track");
    assert_eq!((t.title.as_str(), t.artist.as_deref(), t.id), ("Remote title", Some("Remote artist"), remote_id("b", Z)));
    assert!(controller::is_playing());
    assert_eq!(controller::duration_ms(), LENGTH);
    assert!((controller::volume() - 0.8).abs() < 1e-6);
    // (interpolated between states, from when it came)
    let at = controller::position_at(before + Duration::from_secs(3)).unwrap();
    let late = after.duration_since(before).as_millis() as u64 + 1;
    assert!((13_000 - late..=13_000).contains(&at), "{at}");
    // (paused: it stays)
    from("b", state(Z, 50_000, false));
    assert_eq!(controller::position_at(Instant::now() + Duration::from_secs(10)), Some(50_000));
    assert!(!controller::is_playing());
    // (a song changed there that this queue doesn't have: shown from the state)
    from("b", state("/storage/emulated/0/Other/w.flac", 0, true));
    assert_eq!(controller::current().unwrap().id, remote_id("b", "/storage/emulated/0/Other/w.flac"));
    // (the local player untouched)
    assert!(!player().is_playing());
    assert_eq!(player().current_index(), Some(3));
}

#[test]
fn controls_go_to_the_remote() {
    let _one = one();
    let (fake, _) = setup("controls");
    let n = remote_session(fake);
    from("b", state(Z, 10_000, true));
    controller::toggle();
    assert!(!controller::is_playing(), "shown paused at once");
    controller::toggle();
    controller::next();
    controller::previous();
    controller::seek(70_000);
    let at = controller::position_at(Instant::now()).unwrap();
    assert!((70_000..70_500).contains(&at), "{at}");
    controller::set_volume(0.3);
    let s = sent(fake);
    let to_b: Vec<Message> = s[n..].iter().map(|(d, m)| { assert_eq!(d, "b"); m.clone() }).collect();
    assert_eq!(
        to_b,
        vec![
            control(Action::Pause, None, None),
            control(Action::Play, None, None),
            control(Action::Next, None, None),
            control(Action::Previous, None, None),
            control(Action::Seek, Some(70_000), None),
            control(Action::Volume, None, Some(0.3)),
        ]
    );
    // (nothing done here)
    assert!(!player().is_playing());
    assert_eq!(player().current_index(), Some(3));
    // (a send that fails tears nothing down: a locked phone, Konrul away a moment)
    fake.world().send_error = Some("device_offline".into());
    controller::toggle();
    sent(fake);
    assert!(remote_output(false, false)(&controller::output()));
}

#[test]
fn no_ack_in_10s_stays_here() {
    let _one = one();
    let (fake, _) = setup("no-ack");
    mixed_queue(3, 42_000);
    controller::choose(Some("b".into()));
    sent(fake);
    let now = Instant::now();
    controller::tick(now + Duration::from_secs(9));
    assert!(remote_output(false, false)(&controller::output()));
    controller::tick(now + Duration::from_secs(11));
    assert_eq!(controller::output(), Output::Here);
    assert_eq!(waiting_message(), Some(Shown::Remote(Notice::Unreachable)));
    controller::apply(player());
    assert!(player().is_playing(), "playback stays here");
    assert_eq!(player().current_index(), Some(3));
    // (a late start there is called off)
    assert_eq!(sent(fake).last(), Some(&("b".to_string(), Bye::from(Side::Controller))));
    // (an ack after giving up changes nothing)
    from("b", ack_ok());
    assert_eq!(controller::output(), Output::Here);
}

#[test]
fn unreachable_device_stays_here() {
    let _one = one();
    let (fake, _) = setup("unreachable");
    fake.world().devices.get_mut("b").unwrap().online = false;
    mixed_queue(3, 42_000);
    controller::choose(Some("b".into()));
    sent(fake);
    assert_eq!(controller::output(), Output::Here);
    assert_eq!(waiting_message(), Some(Shown::Remote(Notice::Unreachable)));
    controller::apply(player());
    assert!(player().is_playing());
}

#[test]
fn pending_then_no_answer_in_60s() {
    let _one = one();
    let (fake, _) = setup("pending");
    mixed_queue(3, 42_000);
    controller::choose(Some("b".into()));
    sent(fake);
    from("b", Message::Ack(Ack { ok: false, pending: true, error: None }));
    assert!(remote_output(false, true)(&controller::output()));
    let now = Instant::now();
    // (asking takes longer than an ack: no failure at 10 s)
    controller::tick(now + Duration::from_secs(30));
    assert!(remote_output(false, true)(&controller::output()));
    controller::tick(now + Duration::from_secs(61));
    assert_eq!(controller::output(), Output::Here);
    assert_eq!(waiting_message(), Some(Shown::Remote(Notice::NoAnswer)));
    // (the question there let go: a late "Allow" won't start it)
    assert_eq!(sent(fake).last(), Some(&("b".to_string(), Bye::from(Side::Controller))));
    controller::apply(player());
    assert!(player().is_playing());
}

#[test]
fn pending_then_allowed_plays_there() {
    let _one = one();
    let (fake, _) = setup("allowed");
    mixed_queue(3, 42_000);
    controller::choose(Some("b".into()));
    sent(fake);
    from("b", Message::Ack(Ack { ok: false, pending: true, error: None }));
    controller::tick(Instant::now() + Duration::from_secs(40));
    from("b", ack_ok());
    assert!(remote_output(false, false)(&controller::output()));
    controller::apply(player());
    assert!(!player().is_playing());
}

#[test]
fn refused_shows_not_allowed() {
    let _one = one();
    let (fake, _) = setup("refused");
    mixed_queue(3, 42_000);
    controller::choose(Some("b".into()));
    sent(fake);
    from("b", ack_error("refused"));
    assert_eq!(controller::output(), Output::Here);
    assert_eq!(waiting_message(), Some(Shown::Remote(Notice::NotAllowed("b".into()))));
    controller::apply(player());
    assert!(player().is_playing());
}

#[test]
fn missing_shows_remote_track_missing() {
    let _one = one();
    let (fake, _) = setup("missing");
    mixed_queue(3, 42_000);
    controller::choose(Some("b".into()));
    sent(fake);
    from("b", ack_error("missing"));
    assert_eq!(controller::output(), Output::Here);
    assert_eq!(waiting_message(), Some(Shown::Remote(Notice::TrackMissing)));
}

#[test]
fn lost_after_20s_silence() {
    let _one = one();
    let (fake, _) = setup("lost");
    remote_session(fake);
    from("b", state(Z, 10_000, true));
    let now = Instant::now();
    controller::tick(now + Duration::from_secs(15));
    assert!(remote_output(false, false)(&controller::output()));
    controller::tick(now + Duration::from_secs(21));
    assert!(remote_output(true, false)(&controller::output()));
    // (the music plays on there, as far as anyone here knows; it comes back with the next state)
    from("b", state(Z, 40_000, true));
    assert!(remote_output(false, false)(&controller::output()));
}

#[test]
fn lost_remote_can_be_taken_back() {
    let _one = one();
    let (fake, _) = setup("lost-back");
    let n = remote_session(fake);
    from("b", state(Z, 30_000, true));
    controller::tick(Instant::now() + Duration::from_secs(25));
    assert!(remote_output(true, false)(&controller::output()));
    // (Konrul gone: nothing gets through)
    fake.world().send_error = Some("device_offline".into());
    controller::choose(None);
    assert_eq!(controller::output(), Output::Here, "never waits on a lost device");
    controller::apply(player());
    let p = player();
    assert_eq!(p.current_index(), Some(3));
    assert!(p.is_playing());
    assert!((30_000..31_000).contains(&p.position_ms()), "{}", p.position_ms());
    // (asked to stop there anyway, in case it hears)
    controller::settle();
    let calls = fake.calls("apps.send");
    assert_eq!(decode(&calls[n].at("params").at("body")), Some(Message::TakeBack));
}

#[test]
fn take_back_resumes_here_at_remote_position() {
    let _one = one();
    let (fake, _) = setup("take-back");
    let n = remote_session(fake);
    from("b", state(Z, 10_000, true));
    controller::choose(None);
    assert_eq!(sent(fake)[n..], [("b".to_string(), Message::TakeBack)]);
    // (waiting for its last state)
    assert!(matches!(controller::output(), Output::Remote { .. }));
    // (the song was changed there to x meanwhile)
    from("b", state(X, 77_000, true));
    assert_eq!(controller::output(), Output::Here);
    controller::apply(player());
    let p = player();
    assert_eq!(p.current_index(), Some(1));
    assert_eq!(p.position_ms(), 77_000);
    assert!(p.is_playing());
    assert_eq!(p.queue_ids().len(), 5);
}

#[test]
fn take_back_without_an_answer_resumes_from_the_last_state() {
    let _one = one();
    let (fake, _) = setup("take-back-silent");
    remote_session(fake);
    from("b", state(Z, 10_000, false));
    controller::choose(None);
    sent(fake);
    controller::tick(Instant::now() + Duration::from_secs(6));
    assert_eq!(controller::output(), Output::Here);
    controller::apply(player());
    let p = player();
    assert_eq!((p.current_index(), p.position_ms(), p.is_playing()), (Some(3), 10_000, false));
}

#[test]
fn local_play_goes_to_the_remote() {
    let _one = one();
    let (fake, _) = setup("local-play");
    let n = remote_session(fake);
    from("b", state(Z, 10_000, true));
    // (a list played here while b is the output: b plays it, b stays the output)
    assert!(controller::play_here());
    player().queue_list(vec![1, 2], 0);
    controller::play_there(player());
    assert!(remote_output(false, false)(&controller::output()));
    let plays = plays_since(fake, n);
    assert_eq!(plays.len(), 1);
    assert_eq!((plays[0].paths.clone(), plays[0].index, plays[0].position_ms, plays[0].playing), (vec![L1.to_string(), L2.to_string()], 0, 0, true));
    assert_eq!(owners(&plays[0]), vec!["controller", "controller"]);
    let p = player();
    assert_eq!(p.current().map(|t| t.id), Some(1));
    assert!(!p.is_playing(), "nothing sounds here");
    // (the controls still go to b)
    controller::toggle();
    assert!(!p.is_playing());
    assert_eq!(sent(fake).last(), Some(&("b".to_string(), control(Action::Pause, None, None))));
    // (only choosing this device brings it back)
    controller::choose(None);
    assert!(stops_b(fake, n).contains(&Message::TakeBack));
}

#[test]
fn local_player_starting_while_remote_goes_there() {
    let _one = one();
    let (fake, _) = setup("local-start");
    let n = remote_session(fake);
    from("b", state(Z, 10_000, true));
    // (the local player paused: nothing to do)
    controller::local_started(player());
    assert!(remote_output(false, false)(&controller::output()));
    // (something outside the controls starts it, a system control: paused here, its song played there)
    player().toggle();
    controller::local_started(player());
    assert!(remote_output(false, false)(&controller::output()));
    assert!(!player().is_playing());
    let plays = plays_since(fake, n);
    assert_eq!((plays.len(), plays[0].paths[plays[0].index].as_str(), plays[0].position_ms), (1, Z, 0));
}

#[test]
fn accepting_a_play_ends_this_controllers_session() {
    let _one = one();
    let (fake, _) = setup("accepting");
    trust::remember("c", true);
    let n = remote_session(fake);
    from("b", state(Z, 10_000, true));
    // (c sends this Tını music: b is asked for its music back and let go; nothing of b's resumes here)
    from("c", Message::Play(Play { paths: vec!["/music/1.flac".into()], index: 0, position_ms: 0, playing: true, shuffle: false, repeat: "off".into(), ..Default::default() }));
    assert_eq!(receiver::controller(), Some("c".into()));
    assert_eq!(controller::output(), Output::Here);
    // (each peer gets its one message: b's take_back goes out on the controller's thread, c's ack on the relay's,
    // in no promised order between two devices)
    let mut s = sent(fake).split_off(n);
    s.sort_by(|x, y| x.0.cmp(&y.0));
    assert_eq!(s, vec![("b".to_string(), Message::TakeBack), ("c".to_string(), ack_ok())]);
    controller::apply(player());
    assert!(!player().is_playing(), "the receiver's music plays, not the queue sent to b");
    // (b's last state, coming late, changes nothing)
    from("b", state(Z, 11_000, false));
    assert_eq!(controller::output(), Output::Here);
}

#[test]
fn two_devices_controlling_each_other_keep_their_byes_apart() {
    let _one = one();
    let (fake, _) = setup("mutual");
    trust::remember("b", true);
    // (b controls this Tını)
    from("b", local_play(2));
    assert_eq!(receiver::controller(), Some("b".into()));
    // (b's bye as a receiver is a controller's to take: this one's receiver plays on)
    from("b", Bye::from(Side::Receiver));
    assert_eq!(receiver::controller(), Some("b".into()));
    // (this Tını sends b its tracks: it no longer plays for b, which is told so)
    remote_session(fake);
    from("b", state(Z, 10_000, true));
    assert!(remote_output(false, false)(&controller::output()));
    assert_eq!(receiver::controller(), None);
    // (b's bye as a controller is a receiver's to take: the remote stays)
    from("b", Bye::from(Side::Controller));
    assert!(remote_output(false, false)(&controller::output()));
    // (b no longer plays for this one: the controller's session ends)
    from("b", Bye::from(Side::Receiver));
    assert_eq!(controller::output(), Output::Here);
    // (again remote; b's take_back of this Tını's music is the receiver's, not the controller's)
    remote_session(fake);
    from("b", local_play(2));
    assert_eq!(controller::output(), Output::Here, "accepting b's play let b's remote go");
    from("b", Message::TakeBack);
    assert_eq!(receiver::controller(), None);
}

/// A `play` of this device's local song `id`, as `b` sends it.
fn local_play(id: i64) -> Message {
    Message::Play(Play { paths: vec![format!("/music/{id}.flac")], index: 0, position_ms: 0, playing: true, shuffle: false, repeat: "off".into(), ..Default::default() })
}

/// Whether anything sent from `n` on tells `b` to stop or let go (a pause, a controller's bye, a take_back).
fn stops_b(fake: &fake_relay::FakeRelay, n: usize) -> Vec<Message> {
    sent(fake)[n..]
        .iter()
        .filter(|(d, m)| {
            d == "b"
                && matches!(m, Message::TakeBack | Message::Bye(Bye { from: Some(Side::Controller) }))
                || *m == control(Action::Pause, None, None)
        })
        .map(|(_, m)| m.clone())
        .collect()
}

#[test]
fn handing_the_controllers_song_back_to_it_lets_it_go_first() {
    let _one = one();
    let (fake, _) = setup("hand-back");
    trust::remember("b", true);
    // (b steers this Tını: this device's song 2 plays here for b)
    from("b", local_play(2));
    receiver::send_all(receiver::apply(player()));
    assert!(player().is_lent());
    // (the person here plays one of b's own songs, and picks b as the output)
    controller::play_here();
    mixed_queue(3, 42_000);
    controller::local_started(player());
    let queue = player().queue_ids();
    let n = sent(fake).len();
    controller::choose(Some("b".into()));
    // (this Tını no longer plays for b: b is told so first, then sent the play)
    assert_eq!(receiver::controller(), None);
    assert!(!player().is_lent(), "the queue handed on is this device's own now");
    let s = sent(fake)[n..].to_vec();
    assert_eq!(s[0], ("b".to_string(), Bye::from(Side::Receiver)));
    assert!(matches!(&s[1], (d, Message::Play(p)) if d == "b" && p.paths == all_five() && p.index == 3), "{s:?}");
    from("b", ack_ok());
    from("b", state(Z, 42_500, true));
    // (b's take_back, had it crossed the bye, changes nothing here)
    from("b", Message::TakeBack);
    receiver::send_all(receiver::apply(player()));
    controller::apply(player());
    controller::queue_changed(player());
    assert_eq!(player().queue_ids(), queue, "the handed-off queue stays");
    assert!(controller::steering());
    assert!(stops_b(fake, n).is_empty(), "b's music isn't stopped");
}

#[test]
fn a_device_given_its_own_song_back_plays_it_on() {
    for screen_first in [true, false] {
        let _one = one();
        let (fake, _) = setup(if screen_first { "given-back-1" } else { "given-back-2" });
        trust::remember("b", true);
        // (this Tını steers b)
        remote_session(fake);
        from("b", state(Z, 10_000, true));
        let n = sent(fake).len();
        // (b's person hands one of this Tını's songs to it: b lets this one go, then sends the play)
        from("b", Bye::from(Side::Receiver));
        if screen_first {
            // (the bye's music back here, paused, before the play comes)
            controller::apply(player());
        }
        from("b", local_play(1));
        receiver::send_all(receiver::apply(player()));
        controller::apply(player());
        controller::local_started(player());
        controller::queue_changed(player());
        let p = player();
        assert_eq!(p.current().map(|t| t.id), Some(1), "screen first: {screen_first}");
        assert!(p.is_playing(), "the handed-off music plays (screen first: {screen_first})");
        assert!(p.is_lent());
        assert_eq!(receiver::controller(), Some("b".into()));
        assert_eq!(controller::output(), Output::Here);
        assert_eq!(sent(fake)[n..], [("b".to_string(), ack_ok())]);
        controller::settle();
    }
}

#[test]
fn a_bye_without_its_side_ends_both() {
    let _one = one();
    let (fake, _) = setup("old-bye");
    trust::remember("b", true);
    from("b", Message::Play(Play { paths: vec!["/music/2.flac".into()], index: 0, position_ms: 0, playing: true, shuffle: false, repeat: "off".into(), ..Default::default() }));
    remote_session(fake);
    from("b", Message::Bye(Bye::default()));
    assert_eq!(receiver::controller(), None);
    assert_eq!(controller::output(), Output::Here);
}

#[test]
fn bye_returns_to_this_device_paused() {
    let _one = one();
    let (fake, _) = setup("bye");
    remote_session(fake);
    from("b", state(X, 5_000, false));
    // (another device's bye is not this remote's)
    from("c", Bye::from(Side::Receiver));
    assert!(remote_output(false, false)(&controller::output()));
    from("b", Bye::from(Side::Receiver));
    assert_eq!(controller::output(), Output::Here);
    controller::apply(player());
    let p = player();
    assert!(!p.is_playing(), "nothing plays here by surprise");
    assert_eq!((p.current_index(), p.position_ms()), (Some(1), 5_000));
}

#[test]
fn jump_in_the_queue_goes_to_the_remote() {
    let _one = one();
    let (fake, _) = setup("jump");
    let n = remote_session(fake);
    controller::jump(1);
    let s = sent(fake);
    match &s[n..] {
        [(d, Message::Play(p))] => {
            assert_eq!(d, "b");
            assert_eq!((p.paths.clone(), p.index, p.position_ms), (all_five(), 1, 0));
        }
        other => panic!("{other:?}"),
    }
    assert!(remote_output(false, false)(&controller::output()));
    // (a local entry: played there too, b streaming it from here)
    controller::jump(0);
    let p = plays_since(fake, n + 1);
    assert_eq!((p[0].paths[p[0].index].as_str(), p[0].tracks[p[0].index].owner.as_str()), (L1, "controller"));
    assert!(remote_output(false, false)(&controller::output()));
    assert!(!player().is_playing());
}

/// The `play`s sent since `n`.
fn plays_since(fake: &fake_relay::FakeRelay, n: usize) -> Vec<Play> {
    sent(fake)[n..]
        .iter()
        .map(|(d, m)| match m {
            Message::Play(p) if d == "b" => p.clone(),
            other => panic!("{other:?}"),
        })
        .collect()
}

#[test]
fn queue_edits_while_remote_go_as_a_new_play() {
    let _one = one();
    let (fake, _) = setup("queue-edits");
    let mut n = remote_session(fake);
    from("b", state(Z, 20_000, true));
    // (nothing changed: nothing sent)
    controller::queue_changed(player());
    assert!(plays_since(fake, n).is_empty());
    // (x removed here: b plays on at z, where it is)
    player().remove(1);
    controller::queue_changed(player());
    let plays = plays_since(fake, n);
    assert_eq!(plays.len(), 1);
    let p = &plays[0];
    assert_eq!((p.paths.clone(), p.index, p.playing), (vec![L1.to_string(), Y.to_string(), Z.to_string(), L2.to_string()], 2, true));
    assert!((20_000..20_500).contains(&p.position_ms), "{}", p.position_ms);
    n += 1;
    // (one of b's added at the end)
    let w = "/storage/emulated/0/Music/w.flac";
    player().know(vec![remote("b", w)]);
    player().add(&[remote_id("b", w)]);
    controller::queue_changed(player());
    let plays = plays_since(fake, n);
    assert_eq!((plays[0].paths.clone(), plays[0].index), (vec![L1.to_string(), Y.to_string(), Z.to_string(), L2.to_string(), w.to_string()], 2));
    n += 1;
    // (moved before z)
    let at = player().queue_ids().iter().position(|id| *id == remote_id("b", w)).unwrap();
    let z = player().queue_ids().iter().position(|id| *id == remote_id("b", Z)).unwrap();
    player().move_item(at, z);
    controller::queue_changed(player());
    let plays = plays_since(fake, n);
    assert_eq!((plays[0].paths.clone(), plays[0].index), (vec![L1.to_string(), Y.to_string(), w.to_string(), Z.to_string(), L2.to_string()], 3));
    n += 1;
    // (z itself removed: b goes on from the next song here, from its start)
    let z = player().queue_ids().iter().position(|id| *id == remote_id("b", Z)).unwrap();
    player().remove(z);
    controller::queue_changed(player());
    let plays = plays_since(fake, n);
    assert_eq!((plays[0].paths.clone(), plays[0].index, plays[0].position_ms), (vec![L1.to_string(), Y.to_string(), w.to_string(), L2.to_string()], 3, 0));
    assert!(remote_output(false, false)(&controller::output()));
}

/// A queue of `b`'s songs 0 to 9 (and a local one first), `b`'s 3 handed to `b`, accepted.
fn long_session(fake: &fake_relay::FakeRelay) -> usize {
    let p = player();
    let songs: Vec<RemoteTrack> = (0..10).map(|i| remote("b", &song(i))).collect();
    let mut ids = vec![1];
    ids.extend(songs.iter().map(|r| remote_id("b", &r.path)));
    p.know(songs);
    p.play_list(ids, 4);
    if let Some(r) = p.pending_stream() {
        p.stream_ready(r.generation, Ok("http://127.0.0.1/stream".into()));
    }
    controller::choose(Some("b".into()));
    from("b", ack_ok());
    sent(fake).len()
}

fn song(i: usize) -> String {
    format!("/storage/emulated/0/Music/{i}.flac")
}

fn position_of(path: &str) -> usize {
    player().queue_ids().iter().position(|id| *id == remote_id("b", path)).unwrap()
}

#[test]
fn removing_the_remotes_song_sends_the_next_one() {
    let _one = one();
    let (fake, _) = setup("remove-playing");
    let mut n = long_session(fake);
    // (b played on by itself to song 8)
    from("b", state(&song(8), 30_000, true));
    player().remove(position_of(&song(8)));
    controller::queue_changed(player());
    let plays = plays_since(fake, n);
    assert_eq!(plays.len(), 1);
    let p = &plays[0];
    assert_eq!((p.paths[p.index].as_str(), p.position_ms, p.playing), (song(9).as_str(), 0, true));
    assert_eq!(p.paths.len(), 10);
    n += 1;
    // (the last one removed while it plays: nothing follows, the first song (this device's), paused)
    from("b", state(&song(9), 1_000, true));
    player().remove(position_of(&song(9)));
    controller::queue_changed(player());
    let p = &plays_since(fake, n)[0];
    assert_eq!((p.paths[p.index].as_str(), p.position_ms, p.playing), (L1, 0, false));
}

#[test]
fn an_edit_keeps_a_song_the_remote_picked_itself() {
    let _one = one();
    let (fake, _) = setup("own-pick");
    let n = long_session(fake);
    let own = "/storage/emulated/0/Other/own.flac";
    from("b", state(own, 12_000, true));
    player().remove(position_of(&song(5)));
    controller::queue_changed(player());
    let p = &plays_since(fake, n)[0];
    assert_eq!((p.paths[p.index].as_str(), p.playing), (own, true));
    assert!((12_000..12_500).contains(&p.position_ms), "{}", p.position_ms);
    assert!(!p.paths.contains(&song(5)));
    assert_eq!(p.paths.len(), 11);
}

#[test]
fn two_quick_edits_go_on_from_what_the_first_sent() {
    let _one = one();
    let (fake, _) = setup("two-edits");
    let mut n = long_session(fake);
    from("b", state(&song(8), 30_000, true));
    // (the remote's song removed: b goes on at song 9)
    player().remove(position_of(&song(8)));
    controller::queue_changed(player());
    let p = &plays_since(fake, n)[0];
    assert_eq!(p.paths[p.index], song(9));
    n += 1;
    // (another one removed before b's next state: still song 9, the removed song 8 never back)
    player().remove(position_of(&song(2)));
    controller::queue_changed(player());
    let p = &plays_since(fake, n)[0];
    assert_eq!((p.paths[p.index].as_str(), p.playing), (song(9).as_str(), true));
    assert!(p.position_ms < 1_000, "{}", p.position_ms);
    assert!(!p.paths.contains(&song(8)) && !p.paths.contains(&song(2)));
    n += 1;
    // (b's state from before it read the play changes nothing; one naming song 9 is believed again)
    from("b", state(&song(8), 31_000, true));
    player().remove(position_of(&song(0)));
    controller::queue_changed(player());
    let p = &plays_since(fake, n)[0];
    assert_eq!(p.paths[p.index], song(9));
    n += 1;
    from("b", state(&song(9), 50_000, true));
    player().remove(position_of(&song(1)));
    controller::queue_changed(player());
    let p = &plays_since(fake, n)[0];
    assert_eq!(p.paths[p.index], song(9));
    assert!((50_000..50_500).contains(&p.position_ms), "{}", p.position_ms);
}

#[test]
fn an_edit_right_after_a_jump_keeps_the_jump() {
    let _one = one();
    let (fake, _) = setup("jump-edit");
    let mut n = long_session(fake);
    from("b", state(&song(3), 20_000, true));
    controller::jump(position_of(&song(7)));
    let p = &plays_since(fake, n)[0];
    assert_eq!(p.paths[p.index], song(7));
    n += 1;
    // (a reorder before b's next state: from song 7, not back to song 3)
    player().move_item(position_of(&song(1)), position_of(&song(5)));
    controller::queue_changed(player());
    let p = &plays_since(fake, n)[0];
    assert_eq!(p.paths[p.index], song(7));
    assert!(p.position_ms < 1_000, "{}", p.position_ms);
}

#[test]
fn an_edit_while_asking_goes_once_accepted() {
    let _one = one();
    let (fake, _) = setup("edit-asking");
    mixed_queue(3, 42_000);
    controller::choose(Some("b".into()));
    let n = sent(fake).len();
    player().remove(1);
    controller::queue_changed(player());
    assert!(plays_since(fake, n).is_empty(), "not before it is accepted");
    // (the controller's watch keys on this: it turns true with the ack)
    assert!(!controller::steering());
    from("b", ack_ok());
    assert!(controller::steering());
    controller::queue_changed(player());
    let p = &plays_since(fake, n)[0];
    assert_eq!((p.paths.clone(), p.index), (vec![L1.to_string(), Y.to_string(), Z.to_string(), L2.to_string()], 2));
}

#[test]
fn shuffle_and_repeat_while_remote_go_too() {
    let _one = one();
    let (fake, _) = setup("shuffle-repeat");
    let mut n = remote_session(fake);
    from("b", state(Z, 5_000, false));
    player().set_repeat(tini_library::Repeat::All);
    controller::queue_changed(player());
    let plays = plays_since(fake, n);
    assert_eq!((plays[0].repeat.as_str(), plays[0].shuffle, plays[0].position_ms, plays[0].playing), ("all", false, 5_000, false));
    assert_eq!(plays[0].paths[plays[0].index], Z);
    n += 1;
    player().set_shuffle(true);
    controller::queue_changed(player());
    let plays = plays_since(fake, n);
    assert!(plays[0].shuffle);
    assert_eq!(plays[0].paths[plays[0].index], Z);
    assert_eq!(plays[0].paths.len(), 5);
}

#[test]
fn take_back_resumes_a_song_this_queue_lacks() {
    let _one = one();
    let (fake, _) = setup("take-back-other");
    remote_session(fake);
    from("b", state(Z, 1_000, true));
    controller::choose(None);
    // (the song was changed there to one this queue never had)
    let w = "/storage/emulated/0/Other/w.flac";
    from("b", state(w, 33_000, true));
    controller::apply(player());
    let p = player();
    assert_eq!(p.current().map(|t| t.id), Some(remote_id("b", w)));
    assert_eq!(p.position_ms(), 33_000);
    assert!(p.is_playing());
    assert_eq!(p.queue_ids().len(), 6);
}

#[test]
fn this_devices_song_playing_there_shows_and_comes_back_as_its_own() {
    let _one = one();
    let (fake, _) = setup("own-there");
    remote_session(fake);
    let own = |path: &str, position_ms: u64| match state(path, position_ms, true) {
        Message::State(s) => Message::State(State { owner: "controller".into(), ..s }),
        _ => unreachable!(),
    };
    from("b", own(L2, 7_000));
    assert_eq!(controller::current().map(|t| t.id), Some(2));
    controller::choose(None);
    from("b", own(L2, 9_000));
    controller::apply(player());
    let p = player();
    assert_eq!(p.current().map(|t| t.id), Some(2));
    assert_eq!(p.position_ms(), 9_000);
    assert_eq!(p.queue_ids().len(), 5);
}

#[test]
fn choices_list_the_devices_with_tini() {
    let _one = one();
    let (_fake, _) = setup("choices");
    let device = |id: &str, name: &str, online: bool| Device { id: id.into(), name: name.into(), platform: "android".into(), online, takes_fling: false };
    // (whatever plays, a local track too: b and c have Tını, d hasn't)
    mixed_queue(0, 0);
    controller::choices();
    controller::settle();
    assert_eq!(controller::choices(), vec![("b".to_string(), "Phone".to_string()), ("c".to_string(), "Tablet".to_string())]);
    // (c offline: not offered)
    set_konrul_state(KonrulState::Ready(vec![device("b", "Phone", true), device("c", "Tablet", false), device("d", "Laptop", true)]));
    assert_eq!(controller::choices(), vec![("b".to_string(), "Phone".to_string())]);
}

#[test]
fn receivers_messages_still_reach_the_receiver() {
    let _one = one();
    let (fake, _) = setup("dispatch");
    trust::remember("c", true);
    tini::library::install_library(Library::new(vec![local(1), local(2)]));
    // (a controller's play: the receiver's, whatever this Tını controls)
    from("c", Message::Play(Play { paths: vec!["/music/1.flac".into()], index: 0, position_ms: 0, playing: true, shuffle: false, repeat: "off".into(), ..Default::default() }));
    assert_eq!(receiver::controller(), Some("c".into()));
    assert_eq!(controller::output(), Output::Here);
    // (a state from a device this one doesn't control: ignored)
    from("c", state(Z, 1, true));
    assert_eq!(controller::output(), Output::Here);
    from("c", Bye::from(Side::Controller));
    assert_eq!(receiver::controller(), None);
    let _ = sent(fake);
}
