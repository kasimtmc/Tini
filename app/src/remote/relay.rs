//! What this Tını says to another device's Tını, through Konrul's app-message relay: a message sent to Tını on a
//! paired device ([`send`]), whether Tını is there ([`has_tini`]), and the messages that come, read from Konrul's
//! `events` and handed to one handler ([`on_message`]). The relay is used only while Konrul's `status` lists it among
//! its `features` ([`available`]). Konrul's names for all this are kept here alone.
//!
//! Every call blocks (up to 25 s): on a worker, never on the UI thread. The logs say error codes and counts, never a
//! device, a path or a body.

use crate::konrul::call;
use crate::platform::bridge;
use kompoz::prelude::*;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use tini_konrul::json::{array, string};
use tini_konrul::{Message, decode, encode};

/// Konrul's method for what it is and what it can (`{"features": [...], …}`).
pub const STATUS: &str = "status";
/// The feature in `status`'s `features` that says the relay is there.
pub const FEATURE: &str = "apps.relay";
/// Konrul's method: `{device, app, body, open}` → `{}` once delivered, or one of the codes below.
pub const SEND: &str = "apps.send";
/// Konrul's method: `{device, app}` → `{installed, running}`.
pub const HAS: &str = "apps.has";
/// Konrul's long-poll of its events (`{wait_ms}` → a list).
pub const EVENTS: &str = "events";
/// The event of a message for this app: `{"event": "apps.message", "device", "app", "body"}` (`app`: the sender's).
pub const MESSAGE_EVENT: &str = "apps.message";
/// The app's name in the relay, here and there.
pub const APP: &str = "tini";
/// Raf's name in the relay: from it only a `play_remote`, and only from this device ([`own_device`]).
pub const RAF: &str = "raf";

/// Konrul's answers to [`SEND`] besides ok.
pub const NOT_PAIRED: &str = "not_paired";
pub const DEVICE_OFFLINE: &str = "device_offline";
pub const APP_MISSING: &str = "app_missing";
pub const TOO_BIG: &str = "too_big";
pub const NOT_RUNNING: &str = "not_running";
pub const TIMEOUT: &str = "timeout";
pub const NOT_ALLOWED: &str = "not_allowed";

/// How long a Konrul without the relay is believed before it is asked again (it may be updated meanwhile).
const RECHECK: Duration = Duration::from_secs(60);

/// The listener's long-poll wait, and its pause while the relay isn't there.
const LISTEN_WAIT_MS: u64 = 20_000;
const RETRY_MS: u64 = 10_000;

/// Why a message wasn't sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelayError {
    /// The device isn't paired with this one.
    NotPaired,
    /// The device is paired, and not online.
    Offline,
    /// Tını isn't on the device.
    AppMissing,
    /// The body is larger than Konrul carries.
    TooBig,
    /// Tını is there and not running, and it wasn't asked to be opened.
    NotRunning,
    /// The other Konrul didn't confirm the delivery in time (20 s).
    Timeout,
    /// Konrul doesn't let this app use the relay.
    NotAllowed,
    /// Konrul can't be asked, has no relay, or failed otherwise.
    Konrul,
}

impl RelayError {
    /// The error Konrul's code stands for.
    pub fn from_code(code: &str) -> RelayError {
        match code {
            NOT_PAIRED => RelayError::NotPaired,
            DEVICE_OFFLINE => RelayError::Offline,
            APP_MISSING => RelayError::AppMissing,
            TOO_BIG => RelayError::TooBig,
            NOT_RUNNING => RelayError::NotRunning,
            TIMEOUT => RelayError::Timeout,
            NOT_ALLOWED => RelayError::NotAllowed,
            _ => RelayError::Konrul,
        }
    }
}

/// Whether the relay is there, when that was learnt, and whether Konrul answered (a "no" of a Konrul that couldn't
/// be asked: false); `None`: Konrul not asked yet (or anew).
static KNOWN: Mutex<Option<(bool, Instant, bool)>> = Mutex::new(None);

fn known() -> MutexGuard<'static, Option<(bool, Instant, bool)>> {
    KNOWN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether Konrul has the relay (its `status`'s `features` hold [`FEATURE`]; none said: no): asked once per Konrul, a
/// "no" asked again after a minute. False when Konrul can't be asked (a "no" as well). Blocking.
pub fn available() -> bool {
    if let Some((on, at, _)) = *known()
        && (on || at.elapsed() < RECHECK)
    {
        return on;
    }
    let Ok(status) = call(STATUS, JsonObject::default()) else {
        // (no Konrul to ask: a "no" too, asked again after a minute, not at each look)
        *known() = Some((false, Instant::now(), false));
        return false;
    };
    let on = array(status.get("features")).is_some_and(|features| features.iter().any(|f| string(Some(f)) == Some(FEATURE)));
    *known() = Some((on, Instant::now(), true));
    *own() = string(status.get("device_id")).filter(|d| !d.is_empty()).map(str::to_string);
    on
}

/// This device's Konrul id as its `status` said it last.
fn own() -> MutexGuard<'static, Option<String>> {
    static OWN: Mutex<Option<String>> = Mutex::new(None);
    OWN.lock().unwrap_or_else(|e| e.into_inner())
}

/// This device's Konrul id (its `status`'s `device_id`), asked when not known yet; none when Konrul can't tell.
/// Blocking.
pub fn own_device() -> Option<String> {
    if let Some(id) = own().clone() {
        return Some(id);
    }
    forget();
    available();
    own().clone()
}

/// Forgets what Konrul said of the relay: the next [`available`] asks again (Konrul went, or another came).
pub fn forget() {
    *known() = None;
    *own() = None;
}

/// Sends `message` to Tını on `device` (a Konrul device id); `open` asks Konrul to start Tını there first. Nothing
/// is sent while the relay isn't [`available`]. Blocking.
pub fn send(device: &str, message: &Message, open: bool) -> Result<(), RelayError> {
    if !available() {
        return Err(RelayError::Konrul);
    }
    let params = build_json_object(|o| {
        o.put("app", APP);
        o.put("body", encode(message));
        o.put("device", device);
        o.put("open", open);
    });
    let Err(code) = call(SEND, params) else { return Ok(()) };
    bridge().log(&format!("relay: send failed ({code})"));
    Err(RelayError::from_code(&code))
}

/// Whether Tını is installed on `device` (running or not: a send with `open` starts it). False while the relay isn't
/// [`available`] or Konrul can't tell. Blocking.
pub fn has_tini(device: &str) -> bool {
    if !available() {
        return false;
    }
    let answer = call(
        HAS,
        build_json_object(|o| {
            o.put("app", APP);
            o.put("device", device);
        }),
    );
    let flag = |a: &JsonElement, k: &str| tini_konrul::json::flag(a.get(k)).unwrap_or(false);
    match &answer {
        Ok(a) => bridge().log(&format!("relay: has: installed={} running={}", flag(a, "installed"), flag(a, "running"))),
        Err(code) => bridge().log(&format!("relay: has failed ({code:.20})")),
    }
    answer.is_ok_and(|a| flag(&a, "installed"))
}

/// A message from another device's Tını, as the handler gets it.
#[derive(Clone, Debug, PartialEq)]
pub struct Incoming {
    /// The Konrul device id it came from.
    pub device: String,
    pub message: Message,
    /// When this Tını read it from Konrul's events: one held up here (behind others on the relay's thread) can be
    /// told from a fresh one. How long Konrul kept it before is not known.
    pub received: Instant,
}

/// What the messages from other devices are given to.
type Handler = Arc<Mutex<Box<dyn Fn(Incoming) + Send>>>;

static HANDLER: Mutex<Option<Handler>> = Mutex::new(None);

fn handler() -> Option<Handler> {
    HANDLER.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Whether a handler is set (a state: the listener follows it).
fn listening() -> &'static MutableState<bool> {
    static STATE: OnceLock<MutableState<bool>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(false))
}

/// Gives the messages that come from another device's Tını to `f` (instead of the one given before). They are
/// handled one at a time, in the order they came, on the relay's own thread (`tini-relay`, living as long as the
/// app): `f` may block (send an answer, start playback) without holding up Konrul's events or a download. `f` must
/// not call `on_message`.
pub fn on_message(f: Box<dyn Fn(Incoming) + Send>) {
    *HANDLER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(Mutex::new(f)));
    listening().set(true);
}

/// The relay's thread's queue: the messages read, handled there in order.
fn queue() -> Option<&'static Sender<Incoming>> {
    static QUEUE: OnceLock<Option<Sender<Incoming>>> = OnceLock::new();
    QUEUE
        .get_or_init(|| {
            let (tx, rx) = channel::<Incoming>();
            let spawned = std::thread::Builder::new().name("tini-relay".into()).spawn(move || {
                for incoming in rx {
                    if let Some(h) = handler() {
                        let f = h.lock().unwrap_or_else(|e| e.into_inner());
                        // (a handler's panic loses that message, not the thread)
                        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(incoming))).is_err() {
                            bridge().log("relay: a message's handling failed");
                        }
                    }
                }
            });
            spawned.ok().map(|_| tx)
        })
        .as_ref()
}

/// An `apps.message` event, its body read and checked ([`decode`]), stamped with now, and queued for the relay's
/// thread (never handled on the caller's). Another app's (or one naming no app), one without its device, and a body that isn't a message
/// of this protocol are dropped; from Raf only a `play_remote` is taken, and a `play_remote` only from Raf.
pub(crate) fn deliver(event: &JsonElement) {
    let app = string(event.get("app"));
    if app != Some(APP) && app != Some(RAF) {
        return;
    }
    let Some(device) = string(event.get("device")).filter(|d| !d.is_empty()) else {
        bridge().log("relay: a message without its device dropped");
        return;
    };
    // (a body given as JSON text is read like one given as JSON)
    let body = match event.get("body") {
        Some(JsonElement::Primitive(p)) if p.is_string() => Json.try_parse_to_json_element(p.as_str()).ok(),
        other => other.cloned(),
    };
    let Some(message) = body.as_ref().and_then(decode) else {
        bridge().log("relay: a message dropped");
        return;
    };
    if matches!(message, Message::PlayRemote(_)) != (app == Some(RAF)) {
        bridge().log("relay: a message from the wrong app dropped");
        return;
    }
    let incoming = Incoming { device: device.to_string(), message, received: Instant::now() };
    if queue().is_none_or(|q| q.send(incoming).is_err()) {
        bridge().log("relay: no thread for messages");
    }
}

/// A message Konrul brought otherwise than through its events (Android's broadcast to a Tını that wasn't running):
/// `device` (the sender's Konrul id), `app` (the sender's app) and `body` (JSON text) taken as the `apps.message`
/// event they stand for ([`deliver`]: checked the same way, never handled on the caller's thread).
pub fn broadcast(device: &str, app: &str, body: &str) {
    let event = build_json_object(|o| {
        o.put("app", app);
        o.put("body", body);
        o.put("device", device);
        o.put("event", MESSAGE_EVENT);
    });
    deliver(&event.into());
}

/// `message` from `device` queued for the relay's thread again, as if it came now: a `play` held while the user was
/// asked whether `device` may (never handled on the caller's thread, which may be the UI's).
pub(crate) fn redeliver(device: &str, message: Message) {
    let incoming = Incoming { device: device.to_string(), message, received: Instant::now() };
    if queue().is_none_or(|q| q.send(incoming).is_err()) {
        bridge().log("relay: no thread for messages");
    }
}

/// One long-poll of Konrul's events (shared with transfers: [`crate::konrul::poll_events`]), its messages given to
/// the handler; false, asking nothing, while no handler is set or the relay isn't [`available`], and when Konrul
/// couldn't be asked. Blocking.
pub fn listen_once() -> bool {
    // (a Konrul that couldn't be asked is asked again at once: another device reaches this Tını only while it asks,
    // so a Konrul restarted is found at the listener's next ask, not a minute later)
    if matches!(*known(), Some((false, _, false))) {
        forget();
    }
    if handler().is_none() || !available() {
        return false;
    }
    crate::konrul::poll_events(LISTEN_WAIT_MS)
}

/// Whether the listener's own thread runs ([`start_listener`]): the shell's watcher then asks nothing.
static LISTENER: OnceLock<bool> = OnceLock::new();

/// Konrul's events asked one long-poll after another on a thread of their own (`tini-listen`, living as long as the
/// app), a pause between while no handler is set or the relay isn't there: the messages come with no screen composed
/// (Tını started by Konrul, Android's screen locked), and each ask is a call to Konrul, which counts Tını as running
/// while it calls (Android: within 45 s). The first ask is Konrul's `status` ([`available`]): a desktop Konrul that
/// started Tını gives the message it held on its first request. Started once, by the app's start (never by a test's
/// composition).
pub fn start_listener() {
    LISTENER.get_or_init(|| {
        let spawned = std::thread::Builder::new().name("tini-listen".into()).spawn(|| {
            loop {
                if !listen_once() {
                    std::thread::sleep(Duration::from_millis(RETRY_MS));
                }
            }
        });
        if spawned.is_err() {
            bridge().log("relay: no thread to listen");
        }
        spawned.is_ok()
    });
}

/// While a handler is set: Konrul's events asked one long-poll after another on a worker, a pause between when the
/// relay isn't there; nothing while the listener's own thread asks them ([`start_listener`]). In the shell, always
/// composed.
#[kompozable]
pub fn RelayWatcher() {
    let on = listening().get();
    LaunchedEffect(on, async move {
        if !on || LISTENER.get() == Some(&true) {
            return;
        }
        while listening().peek() {
            let polled = with_context_background(Dispatchers::IO, || async { listen_once() }).await;
            if !polled {
                delay(RETRY_MS).await;
            }
        }
    });
}
