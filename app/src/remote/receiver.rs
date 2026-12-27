//! The receiver: this Tını playing what another device's Tını (its *controller*) sends it, and telling it how it
//! goes. A `play` names tracks by this device's paths, as Konrul's `media.list` gave them to the controller; they are
//! found in this library ([`resolve`]), the ones not there left out, and answered with an `ack` (`missing` only when
//! none is there). A device not allowed yet is asked about first ([`trust`]): its `play` is answered `pending` and held,
//! and handled again once the user answers in time. A receiver serves one controller: a `play` from another one takes over, the old one told `bye`.
//! A `play` taken also ends this Tını's own steering of another device ([`super::controller::stand_down`]).
//! While a controller is attached, this Tını's `state` goes to it on every change of the player, and every 5 s while
//! it plays (15 s paused); `take_back` is answered by a last `state`, and the music stops here.
//!
//! A *session* lasts from the first controller's `play` until the last one leaves (`bye`, `take_back`, or a state
//! refused `not_paired`), or is sent away (taken out of the allowed devices in the settings: [`dismiss`]). A state refused otherwise (`not_running`: a locked Android phone stops asking Konrul and
//! looks so within 45 s; offline, a timeout) ends nothing: the music plays on, and the states are only tried every
//! 15 s until one gets through or the controller speaks again. Once the music stops here (paused, or the queue over)
//! and stays so for 10 minutes with no word from the controller and no state getting through, the controller is
//! taken for gone (closed without its `bye`) and the session ends ([`tick`]). Meanwhile the player is lent ([`Player::lend`]): this
//! device's own queue stays saved, and it comes back, paused, as the session ends, with this device's own volume
//! (also when another controller takes over: it starts from that volume). What the user does here meanwhile
//! (another song) is not kept: the session's end brings back the queue from before it. Unless the user hands it on
//! to another device ([`hand_on`]): the session ends then, its controller told `bye`, and what plays is kept.
//!
//! The messages come on the relay's thread ([`receive`], given to [`relay::on_message`]): what they need of the
//! library and the answers are done there, and what they ask of the player is queued for the UI thread, where the
//! player lives ([`apply`], run by [`RemoteReceiver`]). A message read from Konrul more than 30 s before it is
//! handled is dropped. A `play` that comes before the library was read (Tını just started by Konrul, maybe with no
//! screen) waits for it, 8 s at most ([`library_read`]); with no screen, [`crate::headless`] does the UI thread's part.
//! The logs never say a device, a path or a body.

#![allow(non_snake_case)]

use super::relay::{self, Incoming, RelayError};
use super::trust::{self, Decision};
use crate::platform::bridge;
use crate::player::{Player, player};
use kompoz::prelude::*;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, Once, OnceLock};
use std::time::{Duration, Instant};
use tini_konrul::{Ack, Action, Bye, CONTROLLER, Control, Message, Play, RECEIVER, RemoteTrack, Side, State, remote_id};
use tini_library::{Library, Repeat};

/// A message older than this (by when it was read from Konrul) is dropped: one held up here, behind others.
const STALE: Duration = Duration::from_secs(30);
/// How often the state is sent while it plays, and while it is paused (it is sent at once on a change).
const EVERY_PLAYING: Duration = Duration::from_secs(5);
const EVERY_PAUSED: Duration = Duration::from_secs(15);
/// How often a state is tried while the controller can't be reached.
const EVERY_FAILING: Duration = Duration::from_secs(15);
/// How often [`RemoteReceiver`] looks whether a state is due, while a controller is attached.
const TICK_MS: u64 = 1_000;
/// How long a `play` that came before the library was read waits for it: the controller waits 10 s for the answer.
const HOLD: Duration = Duration::from_secs(8);
/// How long a session lasts once the music stopped here with no word from the controller and no state getting to it:
/// it went away without its `bye` (a laptop closed, a Tını that crashed).
const IDLE_END: Duration = Duration::from_secs(10 * 60);

/// [`IDLE_END`] as a test sets it, in ms (0: as it is).
static IDLE_OVERRIDE: AtomicU64 = AtomicU64::new(0);

fn idle_end() -> Duration {
    match IDLE_OVERRIDE.load(Ordering::Relaxed) {
        0 => IDLE_END,
        ms => Duration::from_millis(ms),
    }
}

/// How long a silent session lasts once the music stopped (none: 10 minutes; a test's).
#[doc(hidden)]
pub fn set_idle_end(d: Option<Duration>) {
    IDLE_OVERRIDE.store(d.map_or(0, |d| (d.as_millis() as u64).max(1)), Ordering::Relaxed);
}

/// What a message asks of the player, done on the UI thread.
enum Command {
    /// From `device`, the controller.
    /// From `device`, the controller; `know`: the tracks of other devices it has (streamed from them).
    Play { device: String, know: Vec<RemoteTrack>, ids: Vec<i64>, index: usize, position_ms: u64, playing: bool, shuffle: bool, repeat: Repeat },
    Control(Control),
    /// The controller (this device id) takes the music back: its last state, and stop.
    TakeBack(String),
    /// The session is over: this device's own queue and volume back.
    End,
}

/// A session, as the UI thread keeps it: whose `play` was applied last, and this device's own volume.
struct Session {
    device: String,
    volume: f32,
}

#[derive(Default)]
struct Receiver {
    controller: Option<String>,
    commands: VecDeque<Command>,
    /// The paths the controller sent, by this library's track ids: its states name the tracks by them.
    sent_paths: HashMap<i64, String>,
    /// When the last state was sent, and the player's revision then.
    last: Option<(Instant, u64)>,
    /// The last state couldn't reach the controller: tried again every 15 s, changes or not.
    failing: bool,
    /// The controller spoke, or a state got to it, since the last [`tick`]; when that was last (by `tick`'s clock);
    /// since when the music doesn't play here (none while it plays). Paused and silent for 10 minutes: the session ends.
    contacted: bool,
    contact: Option<Instant>,
    stopped: Option<Instant>,
    /// The session the player is lent to (applied on the UI thread).
    session: Option<Session>,
    /// This library's absolute paths by id, as the platform gave them at the last `play` (Android's; empty on the
    /// desktop, whose library paths are absolute).
    absolute: HashMap<i64, String>,
    /// The last `play` of each device being asked about ([`trust`]): played if it is allowed in time.
    waiting: HashMap<String, Play>,
    /// A `play` that came before the library was read (Tını just started by Konrul), from whom, and when it was read
    /// from Konrul: handled
    /// once the library is read ([`library_read`]).
    early: Option<(String, Play, Instant)>,
}

fn receiver() -> MutexGuard<'static, Receiver> {
    static RECEIVER: OnceLock<Mutex<Receiver>> = OnceLock::new();
    RECEIVER.get_or_init(|| Mutex::new(Receiver::default())).lock().unwrap_or_else(|e| e.into_inner())
}

/// The controller attached (a state: what shows it follows it).
fn attached() -> &'static MutableState<Option<String>> {
    static STATE: OnceLock<MutableState<Option<String>>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(None))
}

/// One more each time a command is queued for the UI thread.
fn queued() -> &'static MutableState<u64> {
    static STATE: OnceLock<MutableState<u64>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(0))
}

/// The device controlling this Tını now (its Konrul id), if any. Read in a composition, that composition runs again
/// when it changes.
pub fn controller() -> Option<String> {
    attached().get()
}

/// Makes `device` the controller (none: no controller), with the receiver locked. As the first one comes and the last
/// one goes, the platform is told ([`Bridge::serve`](crate::platform::Bridge::serve): Android's foreground service),
/// and the work the screen does is done without it whenever it isn't there ([`crate::headless`]).
fn set_controller(r: &mut Receiver, device: Option<String>) {
    if r.controller.is_some() != device.is_some() {
        bridge().serve(device.is_some());
        if device.is_some() {
            crate::headless::ensure_running();
        }
    }
    r.controller = device.clone();
    r.last = None;
    r.failing = false;
    r.contacted = device.is_some();
    r.contact = None;
    r.stopped = None;
    attached().set(device);
}

fn push(r: &mut Receiver, c: Command) {
    r.commands.push_back(c);
    let q = queued();
    q.set(q.peek().wrapping_add(1));
}

/// Forgets every controller and command (a test's fresh start).
#[doc(hidden)]
pub fn reset() {
    let mut r = receiver();
    *r = Receiver::default();
    attached().set(None);
}

/// A message from the relay: dropped when it waited more than 30 s, else [handled](handle). On the relay's thread.
pub fn receive(incoming: Incoming) {
    if incoming.received.elapsed() > STALE {
        bridge().log("remote: a stale message dropped");
        return;
    }
    handle_read(&incoming.device, incoming.message, incoming.received);
}

/// What `device`'s Tını sent this one. Answers are sent from here (blocking); what the player has to do is queued
/// for the UI thread ([`apply`]). `state` and `ack` are a controller's to read, not the receiver's.
pub fn handle(device: &str, message: Message) {
    handle_read(device, message, Instant::now());
}

/// [`handle`], the message read from Konrul at `received` (a `play` waiting for the library counts from then).
fn handle_read(device: &str, message: Message, received: Instant) {
    {
        // (the controller speaks: it is there; it can be reached again, a state at once)
        let mut r = receiver();
        if r.controller.as_deref() == Some(device) {
            r.contacted = true;
            if r.failing {
                r.failing = false;
                r.last = None;
            }
        }
    }
    match message {
        Message::Play(p) => play(device, p, received),
        Message::Control(c) => {
            let mut r = receiver();
            if r.controller.as_deref() == Some(device) {
                push(&mut r, Command::Control(c));
            }
        }
        Message::TakeBack => {
            let mut r = receiver();
            r.waiting.remove(device);
            forget_early(&mut r, device);
            if r.controller.as_deref() == Some(device) {
                set_controller(&mut r, None);
                push(&mut r, Command::TakeBack(device.to_string()));
                push(&mut r, Command::End);
            }
        }
        Message::Bye(_) => {
            {
                let mut r = receiver();
                r.waiting.remove(device);
                forget_early(&mut r, device);
            }
            leave(device)
        }
        Message::State(_) | Message::Ack(_) | Message::PlayRemote(_) => {}
    }
}

/// `device`'s `play` held for the library let go (it took the music back, or left).
fn forget_early(r: &mut Receiver, device: &str) {
    if r.early.as_ref().is_some_and(|(d, _, _)| d == device) {
        r.early = None;
    }
}

/// `device` leaves, if it is the controller: the session ends.
fn leave(device: &str) {
    let mut r = receiver();
    if r.controller.as_deref() == Some(device) {
        set_controller(&mut r, None);
        push(&mut r, Command::End);
    }
}

/// `device` may no longer control this Tını (the person here took it out of the settings' list, or refused it): its
/// session ends, as by its `bye` (this device's own queue and volume back), and it is told so (`bye`, on a thread of
/// its own: the caller may be the UI's). A `play` of it held for an answer stays (a refusal answers it). Any thread.
pub(crate) fn dismiss(device: &str) {
    let was = {
        let mut r = receiver();
        let was = r.controller.as_deref() == Some(device);
        if was {
            set_controller(&mut r, None);
            push(&mut r, Command::End);
        }
        was
    };
    if was {
        bridge().log("remote: a removed device's session ended");
        let device = device.to_string();
        let spawned = std::thread::Builder::new()
            .name("tini-answer".into())
            .spawn(move || {
                let _ = relay::send(&device, &Bye::from(Side::Receiver), false);
            });
        if spawned.is_err() {
            bridge().log("remote: no thread for a bye");
        }
    }
}

/// This Tını hands what it plays now on to another device ([`super::controller::choose`]): a session it plays for a
/// controller ends here, what the player has now kept as this device's own (not the queue from before the session:
/// it may be what is being handed on), with this device's own volume. The controller it played for, if any, to be
/// told `bye` (before the handoff's `play`: it may be that device). On the UI thread, the player's.
pub(crate) fn hand_on(p: &Player) -> Option<String> {
    let (device, session) = {
        let mut r = receiver();
        let device = r.controller.clone();
        if device.is_some() {
            set_controller(&mut r, None);
        }
        // (its commands not applied yet are the session's: it is over)
        r.commands.clear();
        (device, r.session.take())
    };
    if let Some(s) = session {
        p.set_volume(s.volume);
        p.keep_lent();
    }
    device
}

fn answer(device: &str, ack: Ack) {
    let _ = relay::send(device, &Message::Ack(ack), false);
}

fn refused(code: &str) -> Ack {
    Ack { ok: false, pending: false, error: Some(code.to_string()) }
}

/// A `play` from `device`: its paths found here, the playable ones queued from the asked one (or the next one
/// there, from its start), `device` the controller.
fn play(device: &str, p: Play, received: Instant) {
    match trust::kept(device) {
        Decision::Allowed => {}
        Decision::Refused => {
            receiver().waiting.remove(device);
            return answer(device, refused("refused"));
        }
        Decision::Pending => {
            receiver().waiting.insert(device.to_string(), p);
            answer(device, Ack { ok: false, pending: true, error: None });
            // (asked after the answer: the device's name may have to be asked of Konrul first, a cold phone's)
            return trust::ask(device);
        }
    }
    {
        // (Tını just started, by Konrul, maybe with no screen: its library isn't read yet; the play waits for it, the
        // last one only. Looked at and kept under the receiver's lock: a read sets the status before it takes a held
        // play, so the play is either seen as read or found held)
        let mut r = receiver();
        if crate::library::library().tracks.is_empty() && !crate::library::status().checked {
            r.early = Some((device.to_string(), p, received));
            drop(r);
            crate::headless::ensure_running();
            return;
        }
    }
    let lib = crate::library::library();
    let absolute: HashMap<i64, String> = bridge().audio_paths().into_iter().collect();
    // (this device's own files found in its library; the others become their device's tracks, streamed from it)
    let streamed = streamed_tracks(device, &p);
    let own = resolve(&lib, &absolute, &p.paths);
    let found: Vec<Option<i64>> = (0..p.paths.len())
        .map(|i| match &streamed[i] {
            Some(r) => Some(remote_id(&r.device, &r.path)),
            None => own[i],
        })
        .collect();
    bridge().log(&format!(
        "remote: a play of {} tracks, {} found here, {} streamed (library {}, {} paths known)",
        p.paths.len(),
        own.iter().zip(&streamed).filter(|(id, r)| id.is_some() && r.is_none()).count(),
        streamed.iter().flatten().count(),
        lib.tracks.len(),
        absolute.len()
    ));
    if found.iter().all(Option::is_none) {
        // (nothing read yet: the library may still be coming)
        let scanning = lib.tracks.is_empty() && !crate::library::status().loaded;
        return answer(device, refused(if scanning { "scanning" } else { "missing" }));
    }
    let playable: Vec<Option<i64>> = found
        .iter()
        .zip(&streamed)
        .map(|(id, r)| match r {
            Some(r) => id.filter(|_| r.to_track().playable()),
            None => id.filter(|id| lib.get(*id).is_some_and(|t| t.playable())),
        })
        .collect();
    let know: Vec<RemoteTrack> = streamed.into_iter().flatten().collect();
    let ids: Vec<i64> = playable.iter().flatten().copied().collect();
    if ids.is_empty() {
        return answer(device, refused("unplayable"));
    }
    let index = playable[..p.index].iter().flatten().count().min(ids.len() - 1);
    let position_ms = if playable[p.index].is_some() { p.position_ms } else { 0 };
    let repeat = match p.repeat.as_str() {
        "all" => Repeat::All,
        "one" => Repeat::One,
        _ => Repeat::Off,
    };
    // (this Tını's own music goes: a remote it steers is let go first)
    super::controller::stand_down();
    let old = {
        let mut r = receiver();
        let old = r.controller.clone();
        set_controller(&mut r, Some(device.to_string()));
        r.absolute = absolute;
        r.sent_paths = found.iter().zip(&p.paths).filter_map(|(id, path)| Some(((*id)?, path.clone()))).collect();
        let device = device.to_string();
        push(&mut r, Command::Play { device, know, ids, index, position_ms, playing: p.playing, shuffle: p.shuffle, repeat });
        old
    };
    if let Some(old) = old.filter(|old| old != device) {
        let _ = relay::send(&old, &Bye::from(Side::Receiver), false);
    }
    answer(device, Ack { ok: true, pending: false, error: None });
}

/// The library was read (on the UI thread, or the one doing the screen's work): a `play` that came before it is handled
/// again on the relay's thread while its controller still waits for the answer (8 s since it was read from Konrul), else refused `scanning` (the
/// controller has given up: it never plays by surprise).
pub(crate) fn library_read() {
    let held = receiver().early.take();
    let Some((device, p, at)) = held else { return };
    if at.elapsed() < HOLD {
        relay::redeliver(&device, Message::Play(p));
    } else {
        // (answered on a thread of its own: the caller is the UI's)
        let _ = std::thread::Builder::new().name("tini-answer".into()).spawn(move || answer(&device, refused("scanning")));
    }
}

/// The user answered whether `device` may control this Tını: its `play` held meanwhile is handled again on the
/// relay's thread (played and acked `ok`, or acked `refused`) when the answer came `in_time`; else (the controller has
/// given up) let go.
pub(crate) fn answered(device: &str, in_time: bool) {
    let held = receiver().waiting.remove(device);
    if let Some(p) = held.filter(|_| in_time) {
        relay::redeliver(device, Message::Play(p));
    }
}

/// For each path of `p` from `controller`, the track of the device that has its file when it isn't this one's (the
/// controller's own, or a third device's: streamed from it through Konrul); none for this device's own.
pub fn streamed_tracks(controller: &str, p: &Play) -> Vec<Option<RemoteTrack>> {
    (0..p.paths.len())
        .map(|i| {
            let item = p.tracks.get(i)?;
            let device = match item.owner.as_str() {
                "" | RECEIVER => return None,
                CONTROLLER => controller,
                other => other,
            };
            let path = p.paths[i].clone();
            let name = if item.name.is_empty() { path.rsplit('/').next().unwrap_or_default().to_string() } else { item.name.clone() };
            Some(RemoteTrack {
                device: device.to_string(),
                item: JsonElement::default(),
                path,
                name,
                size: item.size,
                title: item.title.clone(),
                artist: item.artist.clone(),
                album: item.album.clone(),
                duration_ms: item.duration_ms,
                sample_rate: item.sample_rate,
                bits_per_sample: item.bits_per_sample,
                bitrate: item.bitrate,
                ..Default::default()
            })
        })
        .collect()
}

/// The tracks of `lib` at `paths` (as Konrul's `media.list` gives this device's paths), in their order; `None` for a
/// path not in it. Konrul's paths are absolute: on Android MediaStore's `DATA`, matched with the platform's
/// `absolute` paths first (two volumes may hold the same relative path), else by the library's volume-relative path
/// (`/storage/emulated/0/Music/A/1.flac` → `Music/A/1.flac`); on the desktop, the file's path, where this library's
/// is the canonical path without its leading `/`.
pub fn resolve(lib: &Library, absolute: &HashMap<i64, String>, paths: &[String]) -> Vec<Option<i64>> {
    let by_absolute: HashMap<&str, i64> =
        absolute.iter().filter(|(id, _)| lib.get(**id).is_some()).map(|(id, p)| (p.as_str(), *id)).collect();
    let by_path: HashMap<&str, i64> = lib.tracks.iter().map(|t| (t.path.as_str(), t.id)).collect();
    paths
        .iter()
        .map(|path| {
            by_absolute.get(path.as_str()).copied().or_else(|| keys(path).iter().find_map(|k| by_path.get(k.as_str()).copied()))
        })
        .collect()
}

/// The forms `path` may have in this library.
fn keys(path: &str) -> Vec<String> {
    let mut out = Vec::new();
    #[cfg(not(target_os = "android"))]
    if let Some(c) = std::fs::canonicalize(path).ok().and_then(|c| c.to_str().map(str::to_string)) {
        out.push(c.trim_start_matches('/').to_string());
    }
    out.push(path.trim_start_matches('/').to_string());
    if let Some(relative) = storage_relative(path) {
        out.push(relative.to_string());
    }
    out
}

/// An Android path past its storage volume (`/storage/emulated/0/`, `/storage/self/primary/`, `/storage/<volume>/`,
/// `/sdcard/`): MediaStore's relative path and name.
fn storage_relative(path: &str) -> Option<&str> {
    let rest = if let Some(rest) = path.strip_prefix("/sdcard/") {
        rest
    } else {
        let rest = path.strip_prefix("/storage/")?;
        let (volume, rest) = rest.split_once('/')?;
        if volume == "emulated" || volume == "self" { rest.split_once('/')?.1 } else { rest }
    };
    (!rest.is_empty()).then_some(rest)
}

/// Track `id` at this library's `path`, as Konrul's `media.list` gives it (a track the controller didn't send:
/// changed here): its absolute path when the platform gave one, else the desktop's path with its leading `/` (or,
/// on Android without one, the phone's own storage assumed).
pub(crate) fn konrul_path(absolute: &HashMap<i64, String>, id: i64, path: &str) -> String {
    match absolute.get(&id) {
        Some(p) => p.clone(),
        None if cfg!(target_os = "android") => format!("/storage/emulated/0/{path}"),
        None => format!("/{path}"),
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// The player's state as the controller is told it; none without a current track.
fn state_of(p: &Player, r: &Receiver) -> Option<State> {
    state_for(p, r, r.controller.as_deref())
}

/// [`state_of`] as `controller` is told it (the one taking the music back, already let go).
fn state_for(p: &Player, r: &Receiver, controller: Option<&str>) -> Option<State> {
    let t = p.current()?;
    // (another device's file: who has it, the controller or a third device; else this one's)
    let (owner, path) = match p.remote_track(t.id) {
        Some(rt) if controller == Some(rt.device.as_str()) => (CONTROLLER.to_string(), rt.path),
        Some(rt) => (rt.device, rt.path),
        None => (String::new(), r.sent_paths.get(&t.id).cloned().unwrap_or_else(|| konrul_path(&r.absolute, t.id, &t.path))),
    };
    Some(State {
        owner,
        path,
        title: t.title.clone(),
        artist: t.artist.clone().unwrap_or_default(),
        album: t.album.clone().unwrap_or_default(),
        duration_ms: p.duration_ms(),
        position_ms: p.position_ms(),
        playing: p.is_playing(),
        volume: p.volume(),
        at_ms: now_ms(),
        ..Default::default()
    })
}

/// Does what the messages asked of `p` (on the UI thread, the player's); the answers to send.
pub fn apply(p: &Player) -> Vec<(String, Message)> {
    let commands: Vec<Command> = receiver().commands.drain(..).collect();
    let mut out = Vec::new();
    for c in commands {
        match c {
            Command::Play { device, know, ids, index, position_ms, playing, shuffle, repeat } => {
                bridge().log(&format!("remote: playing {} tracks for a controller", ids.len()));
                p.know(know);
                // (a session begins: this device's own queue kept, and its volume; another controller: that volume)
                let own = receiver().session.as_ref().map(|s| (s.device == device, s.volume));
                match own {
                    None => {
                        p.lend();
                        receiver().session = Some(Session { device, volume: p.volume() });
                    }
                    Some((false, volume)) => {
                        p.set_volume(volume);
                        if let Some(s) = receiver().session.as_mut() {
                            s.device = device;
                        }
                    }
                    Some((true, _)) => {}
                }
                p.set_repeat(repeat);
                if p.shuffle() != shuffle {
                    p.set_shuffle(shuffle);
                }
                p.play_list(ids, index);
                if position_ms > 0 {
                    p.seek(position_ms);
                }
                if !playing && p.is_playing() {
                    p.toggle();
                }
            }
            Command::Control(c) => match c.action {
                Action::Pause if p.is_playing() => p.toggle(),
                Action::Play if !p.is_playing() => p.toggle(),
                Action::Pause | Action::Play => {}
                Action::Next => p.next(),
                Action::Previous => p.previous(),
                Action::Seek => p.seek(c.position_ms.unwrap_or(0)),
                Action::Volume => p.set_volume(c.volume.unwrap_or(1.0)),
            },
            Command::TakeBack(device) => {
                let s = state_for(p, &receiver(), Some(&device));
                bridge().log(&format!("remote: taken back (playing={}, a state={})", p.is_playing(), s.is_some()));
                if let Some(s) = s {
                    out.push((device, Message::State(s)));
                }
                if p.is_playing() {
                    p.toggle();
                }
            }
            Command::End => {
                // (this Tını steering another device now: what it handed on stays, not its old queue)
                let away = super::controller::away();
                let session = receiver().session.take();
                bridge().log(&format!("remote: session over (lent={}, away={away}, playing={})", session.is_some(), p.is_playing()));
                if let Some(s) = session {
                    p.set_volume(s.volume);
                    if away { p.keep_lent() } else { p.end_lending() }
                }
            }
        }
    }
    out
}

/// The state to send the controller at `now`, if one is due: none without a controller; at once when the player
/// changed since the last one, else 5 s after it while it plays, 15 s paused. The music stopped here (paused, or the
/// queue over) with no word from the controller and no state getting to it for 10 minutes, the session ends instead
/// (this device's own queue and volume back, the foreground service stopped), and the controller is told `bye` in
/// case it hears. On the UI thread.
pub fn tick(p: &Player, now: Instant) -> Option<(String, Message)> {
    let mut r = receiver();
    let device = r.controller.clone()?;
    if std::mem::take(&mut r.contacted) {
        r.contact = Some(now);
    }
    if p.is_playing() {
        r.stopped = None;
    } else {
        let stopped = *r.stopped.get_or_insert(now);
        let quiet = r.contact.map_or(stopped, |c| c.max(stopped));
        if now.saturating_duration_since(quiet) >= idle_end() {
            bridge().log("remote: a silent session ended");
            set_controller(&mut r, None);
            push(&mut r, Command::End);
            return Some((device, Bye::from(Side::Receiver)));
        }
    }
    let revision = p.revision();
    let every = match (r.failing, p.is_playing()) {
        (true, _) => EVERY_FAILING,
        (false, true) => EVERY_PLAYING,
        (false, false) => EVERY_PAUSED,
    };
    let due = r.last.is_none_or(|(at, seen)| {
        (seen != revision && !r.failing) || now.saturating_duration_since(at) >= every
    });
    if !due {
        return None;
    }
    let state = state_of(p, &r)?;
    r.last = Some((now, revision));
    Some((device, Message::State(state)))
}

/// Sends `out` (blocking: on a worker); a failure is the relay's to log. A state refused `not_paired` ends the
/// controller's session; refused otherwise, the states are tried every 15 s until one gets through.
pub fn send_all(out: Vec<(String, Message)>) {
    for (device, message) in out {
        let state = matches!(message, Message::State(_));
        let sent = relay::send(&device, &message, false);
        if !state {
            continue;
        }
        match sent {
            Err(RelayError::NotPaired) => leave(&device),
            other => {
                let mut r = receiver();
                if r.controller.as_deref() == Some(device.as_str()) {
                    r.failing = other.is_err();
                    r.contacted |= other.is_ok();
                }
            }
        }
    }
}

/// Whether the receiver has work for the UI thread's side now or soon: a controller attached, a `play` waiting for the
/// library, or commands not applied yet (the session's end among them).
pub fn busy() -> bool {
    let r = receiver();
    r.controller.is_some() || r.early.is_some() || !r.commands.is_empty()
}

/// Gives the relay's messages to the receiver and the controller ([`super::dispatch`]), once.
pub fn start() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| relay::on_message(Box::new(super::dispatch)));
}

/// The receiver's side on the UI thread: the relay's messages given to it, what they ask of the player done, and
/// the state sent while a controller is attached (looked at each second; at once on the player's changes). In the
/// root, always composed.
#[kompozable]
pub fn RemoteReceiver() {
    LaunchedEffect((), async { start() });
    let asked = queued().get();
    LaunchedEffect(asked, async move {
        let out = apply(player());
        crate::ui::shell::drain_notices();
        if !out.is_empty() {
            with_context_background(Dispatchers::IO, move || async move { send_all(out) }).await;
        }
    });
    let to = controller();
    let revision = player().revision();
    LaunchedEffect((to.clone(), revision), async move {
        if to.is_none() {
            return;
        }
        loop {
            if let Some(state) = tick(player(), Instant::now()) {
                with_context_background(Dispatchers::IO, move || async move { send_all(vec![state]) }).await;
            }
            delay_ms(TICK_MS).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn android_paths_lose_their_volume() {
        assert_eq!(storage_relative("/storage/emulated/0/Music/A/1.flac"), Some("Music/A/1.flac"));
        assert_eq!(storage_relative("/storage/self/primary/Music/1.flac"), Some("Music/1.flac"));
        assert_eq!(storage_relative("/storage/1A2B-3C4D/Music/1.flac"), Some("Music/1.flac"));
        assert_eq!(storage_relative("/sdcard/Music/1.flac"), Some("Music/1.flac"));
        assert_eq!(storage_relative("/home/u/Music/1.flac"), None);
        assert_eq!(storage_relative("/storage/emulated/0/"), None);
    }
}
