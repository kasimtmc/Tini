//! The controller: this Tını handing its queue to another device's Tını ([`choose`]), and from then on its remote
//! control. Every entry goes: the device's own files by its paths, this device's and a third device's with who has
//! them (the device streams those through Konrul); the local queue stays as it is, silent, and the music comes back
//! to it ([`choose`] with none) at the remote's last track and position. The device stays the output until the user
//! chooses again: what is played here meanwhile goes there ([`play_here`], [`play_there`], [`local_started`]).
//!
//! The `play` is answered with an `ack`: none within 10 s of its delivery, or a refusal → "Couldn't reach the device"
//! (or why), and the music plays on here. `pending` (the user there is being asked) waits up to 60 s for the answer.
//! While remote, the remote's `state` is what Now Playing shows ([`current`], [`is_playing`], [`position_ms`]: the
//! position moving on between states), and the controls ([`toggle`], [`next`], [`previous`], [`seek`],
//! [`set_volume`], [`jump`]) go there, and so do the queue's edits, shuffle and repeat, as a new `play` from where it
//! is ([`queue_changed`]). No state for 20 s → "Connection lost" ([`Output::Remote`]'s `lost`), and the
//! session stays: a send that fails tears nothing down (a locked phone, Konrul away a moment). It ends on the
//! remote's `bye` (back here, paused), and on [`choose`] (`take_back`: its last state, or after 5 s the last one
//! known, resumed here; a lost remote isn't waited for).
//!
//! The remote's messages come on the relay's thread ([`receive`], through [`super::dispatch`]); the sends go out one
//! after another on this module's own thread (`tini-remote-out`), never on the UI thread; what the player has to do
//! is queued for the UI thread ([`apply`]), and the waits are looked at there each second ([`tick`]), both run by
//! [`RemoteController`]. The logs never say a device, a path or a body.

#![allow(non_snake_case)]

use super::relay::{self, Incoming};
use crate::platform::bridge;
use crate::player::{Player, player};
use kompoz::prelude::*;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use tini_konrul::{Action, Bye, CONTROLLER, Control, Item, MAX_PATHS, Message, Play, RECEIVER, RemoteTrack, Side, State, remote_id};
use tini_library::{Repeat, Track};

/// How long the `play`'s `ack` is waited for, from its delivery.
const ACK_WAIT: Duration = Duration::from_secs(10);
/// How long the answer of a device asking its user is waited for.
const APPROVAL_WAIT: Duration = Duration::from_secs(60);
/// No `state` for this long: the connection is lost.
const LIVENESS: Duration = Duration::from_secs(20);
/// How long the last `state` after `take_back` is waited for.
const TAKE_BACK_WAIT: Duration = Duration::from_secs(5);
/// A message read from Konrul longer ago than this is dropped (as the receiver does).
const STALE: Duration = Duration::from_secs(30);
/// How long whether a device has Tını is believed ([`choices`]).
const CHOICES_FOR: Duration = Duration::from_secs(30);
/// The most a `play` body may take: Konrul carries 64 KiB, the other fields and the JSON around the paths take some.
const PLAY_BUDGET: usize = 60 * 1024;
/// How long after the last change of the local queue it is sent again while remote.
const RESEND_MS: u64 = 600;
/// How often [`RemoteController`] looks at the waits.
const TICK_MS: u64 = 1_000;
/// How long after a `play` a state naming another song is still taken for one the remote sent before it read it.
const SETTLE: Duration = Duration::from_secs(5);

/// Where the music plays, as Now Playing shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Output {
    /// On this device.
    #[default]
    Here,
    /// On `device`'s Tını (a Konrul device id): its last `state` (none before the first), whether it went silent
    /// (`lost`), whether its user is being asked (`pending`). Also while the `play` waits for its `ack`, and while the
    /// music is being taken back.
    Remote { device: String, state: Option<State>, lost: bool, pending: bool },
}

/// What the user is told when the music couldn't go to a device (the snackbar's).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// No answer in time, or Konrul couldn't deliver it.
    Unreachable,
    /// Its user didn't answer in time.
    NoAnswer,
    /// Its user (or an earlier answer) refused: the device's id.
    NotAllowed(String),
    /// None of the tracks is in its library (or it is still reading it).
    TrackMissing,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Here,
    /// The `play` sent, its `ack` awaited.
    Asking,
    Remote,
    /// `take_back` sent, its last `state` awaited.
    TakingBack,
}

/// What the player has to do, on the UI thread.
enum Command {
    /// The music stays here (the handoff failed): playing again if it played.
    Resume { play: bool },
    /// The music back from `device`: at the track of its last state (`state`; none: the local current one) and
    /// `position_ms`, playing or not.
    Return { device: String, state: Option<State>, keys: HashMap<Key, i64>, position_ms: u64, play: bool },
}

/// A queue as it was sent: its entries, shuffle, repeat.
type Sent = (Vec<i64>, bool, Repeat);

/// Where a `play` sent the remote: its song, position and playing, and when it was sent.
type SentTo = (Key, u64, bool, Instant);

/// Song `i` of `play` ([`Key`]).
fn play_key(play: &Play, i: usize) -> Key {
    (play.tracks.get(i).map(|t| t.owner.clone()).unwrap_or_default(), play.paths[i].clone())
}

fn sent_to(play: &Play, now: Instant) -> SentTo {
    (play_key(play, play.index), play.position_ms, play.playing, now)
}

fn sent_of(p: &Player) -> Sent {
    (p.queue_ids(), p.shuffle(), p.repeat())
}

#[derive(Default)]
struct Controller {
    phase: Phase,
    /// The device played on (or asked), while not [`Phase::Here`].
    device: String,
    /// One more on each handoff and each end: a send's answer for an older one is ignored.
    epoch: u64,
    /// When the `play` was delivered (the ack's wait starts); none while it is being sent.
    delivered: Option<Instant>,
    /// Since when the device's user is being asked.
    pending: Option<Instant>,
    /// The remote's last state, and when it came.
    state: Option<(State, Instant)>,
    /// When the remote was last heard of.
    heard: Option<Instant>,
    lost: bool,
    /// Since when its last state is awaited ([`Phase::TakingBack`]).
    taking_back: Option<Instant>,
    /// Whether the music played here when it was handed over.
    was_playing: bool,
    /// The local queue as the remote was last sent it: a change goes as a new `play` ([`queue_changed`]).
    sent: Option<Sent>,
    /// The song the remote was last sent to start at: its song until a state says.
    start: Option<Key>,
    /// The songs last sent, by key: the queue entries the remote's states name.
    keys: HashMap<Key, i64>,
    /// Where the last `play` sent the remote (its song, position and playing, and when): where the remote is believed
    /// to be, over its last state, until a state naming that song comes (or one comes 5 s after it: the remote went
    /// elsewhere from there). A state that comes sooner naming another song was sent before the remote read the play.
    sent_to: Option<SentTo>,
    commands: VecDeque<Command>,
    /// Whether a device has Tını, and when that was asked ([`choices`]); the devices being asked now.
    has: HashMap<String, (bool, Instant)>,
    checking: HashSet<String>,
}

fn controller() -> MutexGuard<'static, Controller> {
    static CONTROLLER: OnceLock<Mutex<Controller>> = OnceLock::new();
    CONTROLLER.get_or_init(|| Mutex::new(Controller::default())).lock().unwrap_or_else(|e| e.into_inner())
}

fn output_state() -> &'static MutableState<Output> {
    static STATE: OnceLock<MutableState<Output>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(Output::Here))
}

/// One more on each change of the controller (a state, a choice learnt), and each command queued.
fn revision_state() -> &'static MutableState<u64> {
    static STATE: OnceLock<MutableState<u64>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(0))
}

/// Whether this Tını steers a remote now: the device took the music (not while asking, nor while taking it back).
/// Read in a composition, that composition runs again when it changes.
pub fn steering() -> bool {
    steering_state().get()
}

fn steering_state() -> &'static MutableState<bool> {
    static STATE: OnceLock<MutableState<bool>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(false))
}

/// Whether this Tını plays on (or hands music to, or takes it back from) another device now. Any thread.
pub fn away() -> bool {
    controller().phase != Phase::Here
}

/// Where the music plays now. Read in a composition, that composition runs again when it changes.
pub fn output() -> Output {
    output_state().get()
}

/// One more on every change of the controller (a state came, a command was queued, a device's choice was learnt).
/// Read in a composition, that composition runs again when it changes.
pub fn revision() -> u64 {
    revision_state().get()
}

fn bump() {
    let r = revision_state();
    r.set(r.peek().wrapping_add(1));
}

/// Shows `c` to the UI: its [`Output`], one more [`revision`].
fn publish(c: &Controller) {
    let out = match c.phase {
        Phase::Here => Output::Here,
        _ => Output::Remote {
            device: c.device.clone(),
            state: c.state.as_ref().map(|(s, _)| s.clone()),
            lost: c.lost,
            pending: c.phase == Phase::Asking && c.pending.is_some(),
        },
    };
    if output_state().peek() != out {
        output_state().set(out);
    }
    let steering = c.phase == Phase::Remote;
    if steering_state().peek() != steering {
        steering_state().set(steering);
    }
    bump();
}

/// Forgets the remote, the commands and what is known of the devices (a test's fresh start).
#[doc(hidden)]
pub fn reset() {
    let mut c = controller();
    *c = Controller::default();
    publish(&c);
}

// ---- the sends ----

type Job = Box<dyn FnOnce() + Send>;

/// The sends not done yet.
fn busy() -> &'static (Mutex<usize>, Condvar) {
    static BUSY: OnceLock<(Mutex<usize>, Condvar)> = OnceLock::new();
    BUSY.get_or_init(|| (Mutex::new(0), Condvar::new()))
}

fn outbox() -> Option<&'static Sender<Job>> {
    static OUTBOX: OnceLock<Option<Sender<Job>>> = OnceLock::new();
    OUTBOX
        .get_or_init(|| {
            let (tx, rx) = channel::<Job>();
            let spawned = std::thread::Builder::new().name("tini-remote-out".into()).spawn(move || {
                for job in rx {
                    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).is_err() {
                        bridge().log("remote: a send failed");
                    }
                    let (count, idle) = busy();
                    let mut n = count.lock().unwrap_or_else(|e| e.into_inner());
                    *n = n.saturating_sub(1);
                    idle.notify_all();
                }
            });
            spawned.ok().map(|_| tx)
        })
        .as_ref()
}

/// `job` done on the controller's thread, after the ones before it (it may block on Konrul).
fn later(job: impl FnOnce() + Send + 'static) {
    *busy().0.lock().unwrap_or_else(|e| e.into_inner()) += 1;
    if outbox().is_none_or(|o| o.send(Box::new(job)).is_err()) {
        *busy().0.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        bridge().log("remote: no thread for sends");
    }
}

/// `job` done on a thread of its own, not behind the sends (a device that doesn't answer Konrul's question makes it
/// wait up to Konrul's timeout, and a `play` mustn't wait for that). [`settle`] waits for it too.
fn aside(job: impl FnOnce() + Send + 'static) {
    *busy().0.lock().unwrap_or_else(|e| e.into_inner()) += 1;
    let done = || {
        let (count, idle) = busy();
        let mut n = count.lock().unwrap_or_else(|e| e.into_inner());
        *n = n.saturating_sub(1);
        idle.notify_all();
    };
    let spawned = std::thread::Builder::new().name("tini-remote-ask".into()).spawn(move || {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).is_err() {
            bridge().log("remote: a question failed");
        }
        done();
    });
    if spawned.is_err() {
        done();
        bridge().log("remote: no thread for a question");
    }
}

/// `message` sent to `device` later, its answer let go (a failure is the relay's to log).
fn send_later(device: &str, message: Message) {
    let device = device.to_string();
    later(move || {
        let _ = relay::send(&device, &message, false);
    });
}

/// Waits (up to 10 s) until the sends queued so far are done (a test's).
#[doc(hidden)]
pub fn settle() {
    let (count, idle) = busy();
    let n = count.lock().unwrap_or_else(|e| e.into_inner());
    let _ = idle.wait_timeout_while(n, Duration::from_secs(10), |n| *n > 0);
}

// ---- the session ----

fn push(c: &mut Controller, command: Command) {
    c.commands.push_back(command);
}

/// Back to [`Phase::Here`], what was known of the remote forgotten.
fn end(c: &mut Controller) {
    c.phase = Phase::Here;
    c.epoch = c.epoch.wrapping_add(1);
    c.delivered = None;
    c.pending = None;
    c.state = None;
    c.heard = None;
    c.lost = false;
    c.taking_back = None;
    c.sent = None;
    c.start = None;
    c.keys.clear();
    c.sent_to = None;
}

/// The handoff failed: the music stays here, the user told why; `bye` tells the device not to start it after all.
fn fail(c: &mut Controller, notice: Notice, bye: bool) {
    let device = c.device.clone();
    end(c);
    let play = c.was_playing;
    push(c, Command::Resume { play });
    crate::ui::shell::notify(crate::ui::shell::Message::Remote(notice));
    if bye {
        send_later(&device, Bye::from(Side::Controller));
    }
}

/// `s`'s position at `now`, moved on since it came at `at` while it plays (up to its duration).
fn moved_on(s: &State, at: Instant, now: Instant) -> u64 {
    if !s.playing {
        return s.position_ms;
    }
    let moved = s.position_ms.saturating_add(now.saturating_duration_since(at).as_millis() as u64);
    if s.duration_ms > 0 { moved.min(s.duration_ms) } else { moved }
}

/// The music back here from the remote's last known state (moved on to `now`), playing as it did there (`paused`:
/// paused whatever it did).
fn come_back(c: &mut Controller, now: Instant, paused: bool) {
    let device = c.device.clone();
    let (state, position_ms, playing) = match &c.state {
        Some((s, at)) => (Some(s.clone()), moved_on(s, *at, now), s.playing),
        None => (None, 0, c.was_playing),
    };
    let keys = std::mem::take(&mut c.keys);
    end(c);
    push(c, Command::Return { device, state, keys, position_ms, play: playing && !paused });
}

/// A song as the remote is told it: who has its file (a `play`'s owner: empty, the remote's own; [`CONTROLLER`],
/// this device's; else that device's Konrul id) and its path there.
pub(crate) type Key = (String, String);

/// This device's absolute paths by track id, as Konrul's streams name its files (Android's from the platform; empty on
/// the desktop, whose library paths are absolute).
fn own_paths() -> HashMap<i64, String> {
    if cfg!(target_os = "android") { bridge().audio_paths().into_iter().collect() } else { HashMap::new() }
}

/// Queue entry `id` as `device` is told it ([`Key`]), and what it shows for it; none for a track this player doesn't
/// know.
fn entry_of(p: &Player, device: &str, own: &HashMap<i64, String>, id: i64) -> Option<(Key, Item)> {
    let t = p.track(id)?;
    let key = match p.remote_track(id) {
        Some(r) if r.device == device => (String::new(), r.path),
        Some(r) => (r.device, r.path),
        None => (CONTROLLER.to_string(), super::receiver::konrul_path(own, id, &t.path)),
    };
    let item = Item {
        owner: key.0.clone(),
        name: t.name.clone(),
        size: t.size,
        title: t.title.clone(),
        artist: t.artist.clone().unwrap_or_default(),
        album: t.album.clone().unwrap_or_default(),
        duration_ms: t.duration_ms,
        sample_rate: t.sample_rate,
        bits_per_sample: t.bits_per_sample,
        bitrate: t.bitrate,
    };
    Some((key, item))
}

/// The queue entry `key` names on `device`: one of the songs last sent (`sent`), else another device's track by
/// its path (none for this device's own file not sent).
fn id_of(sent: &HashMap<Key, i64>, device: &str, key: &Key) -> Option<i64> {
    if let Some(id) = sent.get(key) {
        return Some(*id);
    }
    match key.0.as_str() {
        "" | RECEIVER => Some(remote_id(device, &key.1)),
        CONTROLLER => None,
        other => Some(remote_id(other, &key.1)),
    }
}

/// `s`'s song ([`Key`]).
fn key_of_state(s: &State) -> Key {
    let owner = if s.owner == RECEIVER { String::new() } else { s.owner.clone() };
    (owner, s.path.clone())
}

/// The `play` for `device` from `p`'s queue: its entries in order (this device's files, the device's own and a
/// third device's alike: the device streams what isn't its own), the one at `index` (the current one when none)
/// first to play, at `position_ms`; and the songs sent, by key. A queue too long for one message keeps the entries
/// around it.
fn handoff(p: &Player, device: &str, index: Option<usize>, position_ms: u64) -> Option<(Play, HashMap<Key, i64>)> {
    let ids = p.queue_ids();
    let at = index.or_else(|| p.current_index())?;
    let own = own_paths();
    let mut entries = Vec::new();
    let mut start = None;
    for (i, id) in ids.iter().enumerate() {
        if let Some(entry) = entry_of(p, device, &own, *id) {
            if i == at {
                start = Some(entries.len());
            }
            entries.push((entry, *id));
        }
    }
    let (entries, index) = fit(entries, start?);
    Some(play_of(entries, index, position_ms, p))
}

/// A `play` of `entries` (a song, what shows for it, its queue entry) from `index` at `position_ms`, playing, with
/// `p`'s shuffle and repeat; and its songs by key.
fn play_of(entries: Vec<((Key, Item), i64)>, index: usize, position_ms: u64, p: &Player) -> (Play, HashMap<Key, i64>) {
    let sent: HashMap<Key, i64> = entries.iter().map(|((key, _), id)| (key.clone(), *id)).collect();
    // (all the device's own: no tracks, as before)
    let mixed = entries.iter().any(|((key, _), _)| !key.0.is_empty());
    let (paths, tracks): (Vec<String>, Vec<Item>) = entries.into_iter().map(|((key, item), _)| (key.1, item)).unzip();
    let tracks = if mixed { tracks } else { Vec::new() };
    let play = Play { paths, index, position_ms, playing: true, shuffle: p.shuffle(), repeat: repeat_name(p.repeat()).into(), tracks };
    (play, sent)
}

/// `r` as the protocol names it.
fn repeat_name(r: Repeat) -> &'static str {
    match r {
        Repeat::Off => "off",
        Repeat::All => "all",
        Repeat::One => "one",
    }
}

/// The entries a `play` carries, cut down around `index` to what one message holds (the ones after it first), and
/// `index` in them.
fn fit<T>(entries: Vec<((Key, Item), T)>, index: usize) -> (Vec<((Key, Item), T)>, usize) {
    let size = |e: &((Key, Item), T)| {
        let ((key, item), _) = e;
        serde_json::to_string(&key.1).map_or(key.1.len() + 2, |s| s.len()) + 1 + serde_json::to_string(item).map_or(0, |s| s.len() + 1)
    };
    let total: usize = entries.iter().map(size).sum();
    if total <= PLAY_BUDGET && entries.len() <= MAX_PATHS {
        return (entries, index);
    }
    let (mut from, mut to) = (index, index + 1);
    let mut used = size(&entries[index]);
    let fits = |used: usize, more: usize, n: usize| used + more <= PLAY_BUDGET && n < MAX_PATHS;
    while to < entries.len() && fits(used, size(&entries[to]), to - from) {
        used += size(&entries[to]);
        to += 1;
    }
    while from > 0 && fits(used, size(&entries[from - 1]), to - from) {
        used += size(&entries[from - 1]);
        from -= 1;
    }
    let mut entries = entries;
    entries.truncate(to);
    (entries.split_off(from), index - from)
}

/// Plays on `device`'s Tını from now on (`None`: on this device again). Called on the UI thread; nothing blocks.
///
/// A device: the queue goes to it (its own files, this device's and a third device's alike: it streams what isn't
/// its own), from the current one at its position; this device's player pauses. It stays the output until the user
/// chooses again: what is played here from then on goes to it ([`play_here`]). A remote played on
/// another device is let go first, and so is a controller this Tını plays for ([`super::receiver::hand_on`]: what
/// plays is this device's own from then on, and that controller is told `bye` before the `play` goes).
///
/// None: the remote is asked for the music back (`take_back`), and it plays on here from where it was there (a lost
/// remote: from where it was last known, at once). A handoff still awaiting its answer is called off.
pub fn choose(device: Option<String>) {
    let p = player();
    let now = Instant::now();
    let mut c = controller();
    let Some(device) = device else {
        match c.phase {
            Phase::Here | Phase::TakingBack => {}
            Phase::Asking => {
                let device = c.device.clone();
                end(&mut c);
                let play = c.was_playing;
                push(&mut c, Command::Resume { play });
                send_later(&device, Bye::from(Side::Controller));
            }
            Phase::Remote if c.lost => {
                let device = c.device.clone();
                come_back(&mut c, now, false);
                send_later(&device, Message::TakeBack);
            }
            Phase::Remote => {
                c.phase = Phase::TakingBack;
                c.taking_back = Some(now);
                let (device, epoch) = (c.device.clone(), c.epoch);
                later(move || {
                    // (it can't be asked: back from where it was last known)
                    if relay::send(&device, &Message::TakeBack, false).is_err() {
                        let mut c = controller();
                        if c.epoch == epoch && c.phase == Phase::TakingBack {
                            come_back(&mut c, Instant::now(), false);
                            publish(&c);
                        }
                    }
                });
            }
        }
        return publish(&c);
    };
    if c.phase != Phase::Here && c.device == device && c.phase != Phase::TakingBack {
        return;
    }
    let Some((play, keys)) = handoff(p, &device, None, p.position_ms()) else {
        bridge().log("remote: chosen, but nothing to send");
        return;
    };
    bridge().log(&format!("remote: chosen: {} tracks sent", play.paths.len()));
    // (this Tını playing for a controller: that session ends, what plays is handed on, the controller told first)
    if let Some(old) = super::receiver::hand_on(p) {
        send_later(&old, Bye::from(Side::Receiver));
    }
    // (from another remote: as it played there)
    let playing = match c.phase {
        Phase::Here => p.is_playing(),
        _ => c.state.as_ref().is_none_or(|(s, _)| s.playing),
    };
    if c.phase != Phase::Here {
        let old = c.device.clone();
        if matches!(c.phase, Phase::Remote | Phase::TakingBack) {
            send_later(&old, Message::Control(Control { action: Action::Pause, position_ms: None, volume: None }));
        }
        send_later(&old, Bye::from(Side::Controller));
    }
    end(&mut c);
    c.was_playing = playing;
    c.phase = Phase::Asking;
    c.device = device.clone();
    c.sent = Some(sent_of(p));
    c.start = Some(play_key(&play, play.index));
    c.keys = keys;
    let play = Play { playing, ..play };
    let epoch = c.epoch;
    publish(&c);
    drop(c);
    if p.is_playing() {
        p.toggle();
    }
    later(move || {
        let sent = relay::send(&device, &Message::Play(play), true);
        let mut c = controller();
        if c.epoch != epoch {
            return;
        }
        match sent {
            Ok(()) => {
                if c.phase == Phase::Asking {
                    c.delivered.get_or_insert_with(Instant::now);
                }
            }
            Err(e) if c.phase == Phase::Asking => {
                bridge().log(&format!("remote: the play wasn't sent ({e:?})"));
                fail(&mut c, Notice::Unreachable, false)
            }
            Err(_) => {}
        }
        publish(&c);
    });
}

/// Something is about to be played (a track tapped, a list played): true while the music plays on another device,
/// which stays the output (the caller queues it paused and calls [`play_there`]); a handoff still waiting, or
/// music being taken back, is called off (false: it plays here).
pub fn play_here() -> bool {
    if controller().phase == Phase::Remote {
        return true;
    }
    let_go();
    false
}

/// The remote this Tını steers (or asks, or takes back from) paused and let go.
fn let_go() {
    let mut c = controller();
    let device = c.device.clone();
    match c.phase {
        Phase::Here => return,
        Phase::Asking => send_later(&device, Bye::from(Side::Controller)),
        Phase::Remote | Phase::TakingBack => {
            send_later(&device, Message::Control(Control { action: Action::Pause, position_ms: None, volume: None }));
            send_later(&device, Bye::from(Side::Controller));
        }
    }
    end(&mut c);
    c.commands.clear();
    publish(&c);
}

/// This Tını's receiver takes a `play` from another device: its own music goes, so a remote this Tını steers is
/// asked for its music back (`take_back`: it stops there and its own queue comes back) and let go, a handoff still
/// waiting called off; nothing resumes here (the receiver's music plays). One device is a controller or a receiver,
/// never both at once. Any thread (the relay's).
pub fn stand_down() {
    let mut c = controller();
    let device = c.device.clone();
    match c.phase {
        Phase::Here => {
            // (a remote's music coming back here, not applied yet: the receiver's music plays instead)
            if !c.commands.is_empty() {
                c.commands.clear();
                publish(&c);
            }
            return;
        }
        Phase::Asking => send_later(&device, Bye::from(Side::Controller)),
        Phase::Remote => send_later(&device, Message::TakeBack),
        // (asked already)
        Phase::TakingBack => {}
    }
    end(&mut c);
    c.commands.clear();
    publish(&c);
}

/// The local player plays while the music is elsewhere (or going there): whatever started it (a system control,
/// this Tını's receiver, anything not routed through this module), the remote is let go as by [`play_here`], so
/// two never play at once and the controls aren't left steering a device nobody listens to. On the UI thread, as
/// the player starts ([`RemoteController`]).
pub fn local_started(p: &Player) {
    if !p.is_playing() {
        return;
    }
    let phase = controller().phase;
    match phase {
        Phase::Here => {}
        // (the output is the remote: what started here goes there)
        Phase::Remote => {
            p.toggle();
            play_there(p);
        }
        _ => let_go(),
    }
}

/// The queue sent to the remote from its current entry, at its start, playing (something was just played while the
/// music is there: [`play_here`]). On the UI thread.
pub fn play_there(p: &Player) {
    let Some(device) = target(&controller()) else { return };
    send_play(p, &device, None);
}

/// The queue sent to `device` from entry `index` (the current one when none), at its start: false when there was
/// nothing to send.
fn send_play(p: &Player, device: &str, index: Option<usize>) -> bool {
    let Some((play, keys)) = handoff(p, device, index, 0) else { return false };
    {
        let mut c = controller();
        c.sent = Some(sent_of(p));
        c.start = Some(play_key(&play, play.index));
        c.keys = keys;
        c.sent_to = Some(sent_to(&play, Instant::now()));
    }
    send_later(device, Message::Play(play));
    true
}

/// A message from the relay: dropped when it waited more than 30 s, else [handled](handle). On the relay's thread.
pub fn receive(incoming: Incoming) {
    if incoming.received.elapsed() > STALE {
        bridge().log("remote: a stale message dropped");
        return;
    }
    handle(&incoming.device, incoming.message);
}

/// What `device`'s Tını sent: its `ack`, `state` and `bye` count only from the device played on (or asked); the
/// rest is the receiver's.
pub fn handle(device: &str, message: Message) {
    let now = Instant::now();
    let mut c = controller();
    if c.phase == Phase::Here || c.device != device {
        return;
    }
    if !matches!(message, Message::Ack(_) | Message::State(_) | Message::Bye(_)) {
        return;
    }
    c.heard = Some(now);
    c.lost = false;
    if let Message::Ack(a) = &message {
        let error = a.error.as_deref().unwrap_or("-");
        bridge().log(&format!("remote: answered ok={} pending={} error={:.20}", a.ok, a.pending, error));
    }
    match message {
        Message::Ack(a) if a.ok => {
            if c.phase == Phase::Asking {
                c.phase = Phase::Remote;
            }
        }
        Message::Ack(a) if a.pending => {
            if c.phase == Phase::Asking {
                c.pending.get_or_insert(now);
            }
        }
        Message::Ack(a) => {
            let notice = match a.error.as_deref() {
                Some("refused") => Notice::NotAllowed(device.to_string()),
                Some("missing" | "scanning") => Notice::TrackMissing,
                _ => Notice::Unreachable,
            };
            if c.phase == Phase::Asking {
                fail(&mut c, notice, false);
            } else {
                // (a queue tapped while remote, refused: the remote plays on)
                crate::ui::shell::notify(crate::ui::shell::Message::Remote(notice));
            }
        }
        Message::State(s) => match c.phase {
            Phase::TakingBack => {
                c.state = Some((s, now));
                come_back(&mut c, now, false);
            }
            _ => {
                // (a state: the device took it, its ack still on the way)
                c.phase = Phase::Remote;
                c.pending = None;
                if c.sent_to.as_ref().is_some_and(|(key, .., at)| *key == key_of_state(&s) || now.saturating_duration_since(*at) >= SETTLE) {
                    c.sent_to = None;
                }
                c.state = Some((s, now));
            }
        },
        Message::Bye(_) => match c.phase {
            Phase::Asking => {
                end(&mut c);
            }
            _ => come_back(&mut c, now, true),
        },
        _ => {}
    }
    publish(&c);
}

/// Looks at the waits at `now`: an `ack` not come 10 s after the `play` was delivered, an approval not come in
/// 60 s (the handoff fails, the music stays here), a remote silent for 20 s (lost), a `take_back` unanswered for
/// 5 s (the music back from the last known state). On the UI thread, each second while remote.
pub fn tick(now: Instant) {
    let mut c = controller();
    match c.phase {
        Phase::Here => return,
        Phase::Asking => match (c.pending, c.delivered) {
            (Some(since), _) if now.saturating_duration_since(since) >= APPROVAL_WAIT => {
                fail(&mut c, Notice::NoAnswer, true)
            }
            (None, Some(since)) if now.saturating_duration_since(since) >= ACK_WAIT => {
                fail(&mut c, Notice::Unreachable, true)
            }
            _ => return,
        },
        Phase::Remote => {
            let silent = c.heard.is_some_and(|h| now.saturating_duration_since(h) >= LIVENESS);
            if !silent || c.lost {
                return;
            }
            c.lost = true;
        }
        Phase::TakingBack => {
            if !c.taking_back.is_some_and(|t| now.saturating_duration_since(t) >= TAKE_BACK_WAIT) {
                return;
            }
            come_back(&mut c, now, false);
        }
    }
    publish(&c);
}

/// Does what the controller asks of `p` (on the UI thread, the player's): the music back here.
pub fn apply(p: &Player) {
    let commands: Vec<Command> = controller().commands.drain(..).collect();
    for command in commands {
        match command {
            Command::Resume { play } => {
                if play && !p.is_playing() {
                    p.toggle();
                }
            }
            Command::Return { device, state, keys, position_ms, play } => {
                let ids = p.queue_ids();
                let id = state.as_ref().and_then(|s| id_of(&keys, &device, &key_of_state(s)));
                let found = id.and_then(|id| ids.iter().position(|i| *i == id));
                // (a song there that this queue doesn't have: put in after the local current one)
                let found = found.or_else(|| {
                    let (s, id) = (state.as_ref()?, id?);
                    p.know(vec![remote_track_of(&device, s)?]);
                    p.play_next(&[id]);
                    p.queue_ids().iter().position(|i| *i == id)
                });
                match (found, p.current_index()) {
                    (Some(index), _) => p.resume_at(index, position_ms, play),
                    // (not even that: the local one where it was)
                    (None, Some(index)) => p.resume_at(index, p.position_ms(), play),
                    (None, None) => {}
                }
            }
        }
    }
    crate::ui::shell::drain_notices();
}

// ---- what Now Playing shows ----

/// The remote's last state and when it came, while remote and one came.
fn remote_state() -> Option<(String, State, Instant)> {
    let c = controller();
    if c.phase == Phase::Here {
        return None;
    }
    c.state.as_ref().map(|(s, at)| (c.device.clone(), s.clone(), *at))
}

/// Whether the output is remote ([`output`] read: a composition follows it).
fn shows_remote() -> bool {
    matches!(output(), Output::Remote { state: Some(_), .. })
}

/// The track `state` names on `device`: the one this player knows by that path, else made from the state; its
/// names and duration the state's.
fn track_of(p: &Player, device: &str, s: &State) -> Track {
    let id = id_of(&controller().keys, device, &key_of_state(s));
    let known = id.and_then(|id| p.track(id));
    let made = || remote_track_of(device, s).unwrap_or_else(|| RemoteTrack { device: device.to_string(), path: s.path.clone(), ..Default::default() }).to_track();
    let mut t = known.unwrap_or_else(made);
    if !s.title.is_empty() {
        t.title = s.title.clone();
    }
    t.artist = (!s.artist.is_empty()).then(|| s.artist.clone());
    t.album = (!s.album.is_empty()).then(|| s.album.clone());
    if s.duration_ms > 0 {
        t.duration_ms = s.duration_ms;
    }
    t
}

/// The track `s` names (on `device`, or the device that has its file), as far as the state tells it (Konrul's
/// stream takes it by its path); none for this device's own file.
fn remote_track_of(device: &str, s: &State) -> Option<RemoteTrack> {
    let owner = match s.owner.as_str() {
        "" | RECEIVER => device,
        CONTROLLER => return None,
        other => other,
    };
    Some(RemoteTrack {
        device: owner.to_string(),
        item: serde_json::Value::Null,
        path: s.path.clone(),
        name: s.path.rsplit('/').next().unwrap_or_default().to_string(),
        size: 0,
        title: s.title.clone(),
        artist: s.artist.clone(),
        album: s.album.clone(),
        track: 0,
        duration_ms: s.duration_ms,
        ..Default::default()
    })
}

/// The track Now Playing shows: the remote's (from its state), else the player's current one.
pub fn current() -> Option<Track> {
    if shows_remote()
        && let Some((device, s, _)) = remote_state()
    {
        return Some(track_of(player(), &device, &s));
    }
    player().current()
}

/// Whether it plays: the remote (as its state says), else the player.
pub fn is_playing() -> bool {
    if shows_remote()
        && let Some((_, s, _)) = remote_state()
    {
        return s.playing;
    }
    player().is_playing()
}

/// The remote's position at `now` (its last state's, moved on since while it plays); none while not remote.
pub fn position_at(now: Instant) -> Option<u64> {
    remote_state().map(|(_, s, at)| moved_on(&s, at, now))
}

/// The position Now Playing shows: the remote's ([`position_at`] now), else the player's.
pub fn position_ms() -> u64 {
    if shows_remote()
        && let Some(at) = position_at(Instant::now())
    {
        return at;
    }
    player().position_ms()
}

/// The duration Now Playing shows: the remote's, else the player's.
pub fn duration_ms() -> u64 {
    if shows_remote()
        && let Some((_, s, _)) = remote_state()
        && s.duration_ms > 0
    {
        return s.duration_ms;
    }
    player().duration_ms()
}

/// The volume (`0..=1`): the remote Tını's output gain, else this player's.
pub fn volume() -> f32 {
    if shows_remote()
        && let Some((_, s, _)) = remote_state()
    {
        return s.volume;
    }
    player().volume()
}

// ---- the controls ----

/// The device the controls go to, while remote (not while asking, nor while taking back).
fn target(c: &Controller) -> Option<String> {
    (c.phase == Phase::Remote).then(|| c.device.clone())
}

/// `control` to the remote, the state shown changed at once by `change` (the next state corrects it); false (nothing
/// sent) while not remote.
fn steer(control: Control, change: impl FnOnce(&mut State, Instant)) -> bool {
    let mut c = controller();
    if c.phase == Phase::Asking || c.phase == Phase::TakingBack {
        // (a handoff waiting, the music coming back: no control means anything now)
        return true;
    }
    let Some(device) = target(&c) else { return false };
    let now = Instant::now();
    if let Some((s, at)) = c.state.as_mut() {
        s.position_ms = moved_on(s, *at, now);
        *at = now;
        change(s, now);
    }
    publish(&c);
    drop(c);
    send_later(&device, Message::Control(control));
    true
}

fn plain(action: Action) -> Control {
    Control { action, position_ms: None, volume: None }
}

/// Play or pause: the remote's, else this player's.
pub fn toggle() {
    let playing = controller().state.as_ref().is_none_or(|(s, _)| s.playing);
    let action = if playing { Action::Pause } else { Action::Play };
    if !steer(plain(action), |s, _| s.playing = !playing) {
        player().toggle();
    }
}

/// The next track: the remote's, else this player's.
pub fn next() {
    if !steer(plain(Action::Next), |_, _| {}) {
        player().next();
    }
}

/// The previous track: the remote's, else this player's.
pub fn previous() {
    if !steer(plain(Action::Previous), |_, _| {}) {
        player().previous();
    }
}

/// To `ms` in the track: the remote's, else this player's.
pub fn seek(ms: u64) {
    if !steer(Control { action: Action::Seek, position_ms: Some(ms), volume: None }, |s, _| s.position_ms = ms) {
        player().seek(ms);
    }
}

/// The output gain (`0..=1`): the remote Tını's, else this player's.
pub fn set_volume(volume: f32) {
    let v = if volume.is_finite() { volume.clamp(0.0, 1.0) } else { 1.0 };
    if !steer(Control { action: Action::Volume, position_ms: None, volume: Some(v) }, |s, _| s.volume = v) {
        player().set_volume(v);
    }
}

/// Queue entry `index` tapped: while remote, it plays there (the queue sent again, from that one); else here.
pub fn jump(index: usize) {
    let p = player();
    let device = target(&controller());
    if let Some(device) = device
        && send_play(p, &device, Some(index))
    {
        return;
    }
    p.jump(index);
}

/// The local queue changed while remote (an entry removed, moved or added, shuffle or repeat turned): the device's
/// entries go to it again as a new `play`. Where it goes on is the remote's own song (where the last `play` sent it,
/// until a state names that song; else its last state's), never the local current entry, which stays where the music left it:
/// - still in the queue: from it, at the remote's position, playing as it does;
/// - removed here: from the device's next entry after it (as the queue was last sent) still here, from its start;
///   nothing after it: from the device's first entry, paused;
/// - never in the queue (a song picked on the device): kept, first, at its position, the device's entries after it.
///
/// None of the device's entries left (and no song of its own): the remote is paused and let go. Nothing while the
/// queue is as last sent. On the UI thread, a moment after the last change ([`RemoteController`]).
pub fn queue_changed(p: &Player) {
    let now = Instant::now();
    let mut c = controller();
    if c.phase != Phase::Remote {
        return;
    }
    let sent = sent_of(p);
    if c.sent.as_ref() == Some(&sent) {
        return;
    }
    let device = c.device.clone();
    let ids = &sent.0;
    let old: Vec<i64> = c.sent.as_ref().map(|s| s.0.clone()).unwrap_or_default();
    let theirs = |id: &i64| p.track(*id).is_some();
    // (the remote's song, its position now, and whether it plays: where the last play sent it, until a state says)
    let (song, position, playing) = match (&c.sent_to, &c.state) {
        (Some((path, position, playing, at)), _) => {
            let moved = if *playing { position.saturating_add(now.saturating_duration_since(*at).as_millis() as u64) } else { *position };
            let duration = id_of(&c.keys, &device, path).and_then(|id| p.track(id)).map_or(0, |t| t.duration_ms);
            (Some(path.clone()), if duration > 0 { moved.min(duration) } else { moved }, *playing)
        }
        (None, Some((s, at))) => (Some(key_of_state(s)), moved_on(s, *at, now), s.playing),
        (None, None) => (c.start.clone(), 0, true),
    };
    let song_id = song.as_ref().and_then(|key| id_of(&c.keys, &device, key));
    let in_queue = song_id.and_then(|id| ids.iter().position(|i| *i == id));
    let was_at = song_id.and_then(|id| old.iter().position(|i| *i == id));
    let first = || ids.iter().position(theirs);
    let play = match (in_queue, was_at, song) {
        (Some(i), _, _) => handoff(p, &device, Some(i), position).map(|(play, keys)| (Play { playing, ..play }, keys)),
        (None, Some(k), _) => {
            let next = old[k + 1..].iter().filter(|id| theirs(id)).find_map(|id| ids.iter().position(|i| i == id));
            match next {
                Some(j) => handoff(p, &device, Some(j), 0).map(|(play, keys)| (Play { playing, ..play }, keys)),
                None => first().and_then(|j| handoff(p, &device, Some(j), 0)).map(|(play, keys)| (Play { playing: false, ..play }, keys)),
            }
        }
        (None, None, Some(own)) => {
            let shown = c.state.as_ref().map(|(s, _)| s.clone()).unwrap_or_default();
            let item = Item {
                owner: own.0.clone(),
                title: shown.title,
                artist: shown.artist,
                album: shown.album,
                duration_ms: shown.duration_ms,
                ..Default::default()
            };
            let paths = own_paths();
            let mut entries = vec![((own, item), 0)];
            entries.extend(ids.iter().filter_map(|id| Some((entry_of(p, &device, &paths, *id)?, *id))));
            let (entries, index) = fit(entries, 0);
            let (play, keys) = play_of(entries, index, position, p);
            Some((Play { playing, ..play }, keys))
        }
        (None, None, None) => first().and_then(|j| handoff(p, &device, Some(j), 0)).map(|(play, keys)| (Play { playing: false, ..play }, keys)),
    };
    let Some((play, keys)) = play else {
        // (the queue emptied: the remote paused, still the output)
        c.sent = Some(sent);
        drop(c);
        send_later(&device, Message::Control(plain(Action::Pause)));
        return;
    };
    c.sent = Some(sent);
    c.start = Some(play_key(&play, play.index));
    c.keys = keys;
    c.sent_to = Some(sent_to(&play, now));
    drop(c);
    send_later(&device, Message::Play(play));
}

// ---- the picker's choices ----

/// Device `id`'s name as Konrul gave it; its id while it is unknown. Never blocks.
pub fn device_name(id: &str) -> String {
    use crate::konrul::{KonrulState, konrul_state};
    match konrul_state() {
        KonrulState::Ready(list) => list.into_iter().find(|d| d.id == id && !d.name.is_empty()).map_or_else(|| id.to_string(), |d| d.name),
        _ => id.to_string(),
    }
}

/// The devices the music can go to, as (Konrul device id, name): the paired devices online that have Tını (asked
/// of Konrul on threads of their own, believed 30 s: the list fills as the answers come), whatever plays. On the
/// UI thread; read in a composition, that composition runs again when it changes.
pub fn choices() -> Vec<(String, String)> {
    use crate::konrul::{KonrulState, konrul_state};
    let _ = revision();
    let KonrulState::Ready(devices) = konrul_state() else { return Vec::new() };
    let mut c = controller();
    let mut out = Vec::new();
    for d in devices.into_iter().filter(|d| d.online) {
        let known = c.has.get(&d.id).copied();
        let fresh = known.is_some_and(|(_, at)| at.elapsed() < CHOICES_FOR);
        if !fresh && c.checking.insert(d.id.clone()) {
            let id = d.id.clone();
            aside(move || {
                let has = relay::has_tini(&id);
                let mut c = controller();
                c.checking.remove(&id);
                c.has.insert(id, (has, Instant::now()));
                drop(c);
                bump();
            });
        }
        if known.is_some_and(|(has, _)| has) {
            let name = if d.name.is_empty() { d.id.clone() } else { d.name };
            out.push((d.id, name));
        }
    }
    out
}

/// The controller's side on the UI thread: what it asks of the player done, the local player starting while remote
/// watched ([`local_started`]), and its waits looked at each second while the music is (or is going) elsewhere. In the root, always composed.
#[kompozable]
pub fn RemoteController() {
    let asked = revision();
    LaunchedEffect(asked, async move { apply(player()) });
    let playing = player().is_playing();
    LaunchedEffect(playing, async move { local_started(player()) });
    // (the queue edited while remote: sent again a moment after the last change)
    let edited = (player().revision(), steering());
    LaunchedEffect(edited, async move {
        if !edited.1 {
            return;
        }
        delay_ms(RESEND_MS).await;
        queue_changed(player());
    });
    let away = output() != Output::Here;
    LaunchedEffect(away, async move {
        if !away {
            return;
        }
        loop {
            tick(Instant::now());
            delay_ms(TICK_MS).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use tini_konrul::encode;

    #[test]
    fn a_long_queue_is_cut_around_the_current_track() {
        let entry = |i: usize| (((String::new(), format!("/storage/emulated/0/Music/Some Artist/Some Album/{i:04}.flac")), Item::default()), i);
        let all: Vec<_> = (0..4000).map(entry).collect();
        let (cut, index) = fit(all.clone(), 1000);
        assert_eq!(cut[index].1, 1000);
        let paths: Vec<String> = cut.iter().map(|((k, _), _)| k.1.clone()).collect();
        let body = encode(&Message::Play(Play { paths, index, position_ms: u64::MAX, playing: true, repeat: "all".into(), ..Default::default() }));
        assert!(body.to_string().len() <= 64 * 1024, "{}", body.to_string().len());
        // (the ones after it first: here they fill it, in order)
        assert!(cut.len() > 500);
        assert_eq!(index, 0);
        assert!(cut.iter().enumerate().all(|(n, e)| e.1 == 1000 + n));
        // (near the end, the ones before it fill the rest)
        let (cut, index) = fit(all.clone(), 3990);
        assert_eq!(cut.last().map(|e| e.1), Some(3999));
        assert_eq!(cut[index].1, 3990);
        assert!(index > 500);
        let (cut, index) = fit(all[..10].to_vec(), 3);
        assert_eq!((cut.len(), index), (10, 3));
    }
    // (a mixed queue carries what to show for each, and still fits)
    #[test]
    fn a_mixed_queue_fits_with_what_it_shows() {
        let item = Item { owner: CONTROLLER.into(), name: "x".repeat(60), title: "t".repeat(60), artist: "a".repeat(30), album: "b".repeat(30), size: 9, duration_ms: 9, ..Default::default() };
        let all: Vec<_> = (0..3000).map(|i| (((CONTROLLER.to_string(), format!("/home/someone/Music/Artist/Album/{i:04}.flac")), item.clone()), i)).collect();
        let (cut, index) = fit(all, 10);
        let (paths, tracks): (Vec<String>, Vec<Item>) = cut.into_iter().map(|((k, it), _)| (k.1, it)).unzip();
        let body = encode(&Message::Play(Play { paths, index, repeat: "off".into(), tracks, ..Default::default() }));
        assert!(body.to_string().len() <= 64 * 1024, "{}", body.to_string().len());
    }
}
