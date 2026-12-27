//! What this Tını says to another device's Tını, through Konrul's app-message relay (Konrul's API 6): a message sent
//! to Tını on a paired device ([`send`]), whether Tını is there ([`has_tini`]), and the messages that come, read
//! from Konrul's `events` and handed to one handler ([`on_message`]). The relay is used only while Konrul says its API
//! is 6 or later ([`available`]); a Konrul that refuses the relay's methods anyway turns it off until Konrul is
//! asked anew. Konrul's names for all this are kept here alone: they are Konrul's call, and may change when it ships.
//!
//! Every call blocks (up to 25 s): on a worker, never on the UI thread. The logs say error codes and counts, never a
//! device, a path or a body.

use crate::konrul::call;
use crate::platform::bridge;
use kompoz::prelude::*;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use tini_konrul::{Message, decode, encode};

/// Konrul's method for what it is and its API's version (`{"api_version": n, …}`).
pub const STATUS: &str = "status";
/// Konrul's method: `{device, app, body, open}` → ok, or one of the codes below.
pub const SEND: &str = "apps.send";
/// Konrul's method: `{device, app}` → whether the app is on the device (a bool, or `{has, version}`).
pub const HAS: &str = "apps.has";
/// Konrul's long-poll of its events (`{wait_ms}` → a list).
pub const EVENTS: &str = "events";
/// The event of a message for this app: `{"event": "apps.message", "device", "body"}`.
pub const MESSAGE_EVENT: &str = "apps.message";
/// The app's name in the relay, here and there.
pub const APP: &str = "tini";
/// Konrul's API version from which the relay is there.
pub const API_VERSION: u64 = 6;

/// Konrul's answers to [`SEND`] besides ok.
pub const NOT_PAIRED: &str = "not_paired";
pub const DEVICE_OFFLINE: &str = "device_offline";
pub const APP_MISSING: &str = "app_missing";
pub const TOO_BIG: &str = "too_big";
/// What Konrul says to a method it doesn't have.
pub const UNKNOWN_METHOD: &str = "unknown_method";

/// The protocol this Tını speaks (the bodies' `tini`): a device's Tını speaking another isn't used.
const PROTOCOL: u64 = 1;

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
            _ => RelayError::Konrul,
        }
    }
}

/// Whether the relay is there, and when that was learnt; `None`: Konrul not asked yet (or anew).
static KNOWN: Mutex<Option<(bool, Instant)>> = Mutex::new(None);

fn known() -> MutexGuard<'static, Option<(bool, Instant)>> {
    KNOWN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether Konrul has the relay (its API is [`API_VERSION`] or later): asked once per Konrul (`status`), a "no"
/// asked again after a minute. False when Konrul can't be asked. Blocking.
pub fn available() -> bool {
    if let Some((on, at)) = *known()
        && (on || at.elapsed() < RECHECK)
    {
        return on;
    }
    let Ok(status) = call(STATUS, json!({})) else { return false };
    let on = status.get("api_version").and_then(Value::as_u64).is_some_and(|v| v >= API_VERSION);
    *known() = Some((on, Instant::now()));
    on
}

/// Forgets what Konrul said of the relay: the next [`available`] asks again (Konrul went, or another came).
pub fn forget() {
    *known() = None;
}

/// A Konrul that said API 6 and refused the relay's method: no relay, until it is asked again.
fn turn_off() {
    *known() = Some((false, Instant::now()));
}

/// Sends `message` to Tını on `device` (a Konrul device id); `open` asks Konrul to start Tını there first. Nothing
/// is sent while the relay isn't [`available`]. Blocking.
pub fn send(device: &str, message: &Message, open: bool) -> Result<(), RelayError> {
    if !available() {
        return Err(RelayError::Konrul);
    }
    let params = json!({ "device": device, "app": APP, "body": encode(message), "open": open });
    let code = match call(SEND, params) {
        Ok(answer) => match refusal(&answer) {
            None => return Ok(()),
            Some(code) => code,
        },
        Err(code) => code,
    };
    if code == UNKNOWN_METHOD {
        turn_off();
    }
    bridge().log(&format!("relay: send failed ({code})"));
    Err(RelayError::from_code(&code))
}

/// A refusal Konrul gave as its result rather than as an error (`"not_paired"`, `{"status": "not_paired"}`).
fn refusal(answer: &Value) -> Option<String> {
    let said = match answer {
        Value::String(s) => Some(s.as_str()),
        Value::Object(o) => o.get("status").or_else(|| o.get("error")).and_then(Value::as_str),
        _ => None,
    };
    said.filter(|s| *s != "ok" && !s.is_empty()).map(str::to_string)
}

/// Whether Tını is on `device`, speaking this Tını's protocol (when Konrul says which). False while the relay
/// isn't [`available`] or Konrul can't tell. Blocking.
pub fn has_tini(device: &str) -> bool {
    if !available() {
        return false;
    }
    match call(HAS, json!({ "device": device, "app": APP })) {
        Ok(answer) => installed(&answer),
        Err(code) => {
            if code == UNKNOWN_METHOD {
                turn_off();
            }
            false
        }
    }
}

/// Konrul's [`HAS`] answer: `true`, or `{"has": true, "version": 1}` (the version, when given, must be ours).
fn installed(answer: &Value) -> bool {
    match answer {
        Value::Bool(has) => *has,
        Value::Object(o) => {
            let has = o.get("has").or_else(|| o.get("installed")).and_then(Value::as_bool).unwrap_or(false);
            let version = o.get("version").or_else(|| o.get("tini")).and_then(Value::as_u64);
            has && version.is_none_or(|v| v == PROTOCOL)
        }
        _ => false,
    }
}

/// What a message from another device is given to: its device id, and the message.
type Handler = Arc<Mutex<Box<dyn Fn(String, Message) + Send>>>;

static HANDLER: Mutex<Option<Handler>> = Mutex::new(None);

fn handler() -> Option<Handler> {
    HANDLER.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Whether a handler is set (a state: the listener follows it).
fn listening() -> &'static MutableState<bool> {
    static STATE: OnceLock<MutableState<bool>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(false))
}

/// Gives the messages that come from another device's Tını to `f` (instead of the one given before), from the
/// thread that asked Konrul's events. `f` must not call `on_message`.
pub fn on_message(f: Box<dyn Fn(String, Message) + Send>) {
    *HANDLER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(Mutex::new(f)));
    listening().set(true);
}

/// An `apps.message` event, its body read and checked ([`decode`]), given to the handler. Another app's, one
/// without its device, and a body that isn't a message of this protocol are dropped.
pub(crate) fn deliver(event: &Value) {
    if event.get("app").is_some_and(|a| a != APP) {
        return;
    }
    let Some(device) = event.get("device").and_then(Value::as_str).filter(|d| !d.is_empty()) else {
        bridge().log("relay: a message without its device dropped");
        return;
    };
    // (a body given as JSON text is read like one given as JSON)
    let body = match event.get("body") {
        Some(Value::String(text)) => serde_json::from_str(text).ok(),
        other => other.cloned(),
    };
    let Some(message) = body.as_ref().and_then(decode) else {
        bridge().log("relay: a message dropped");
        return;
    };
    if let Some(h) = handler() {
        let f = h.lock().unwrap_or_else(|e| e.into_inner());
        f(device.to_string(), message);
    }
}

/// One long-poll of Konrul's events (shared with transfers: [`crate::konrul::poll_events`]), its messages given to
/// the handler; false, asking nothing, while no handler is set or the relay isn't [`available`], and when Konrul
/// couldn't be asked. Blocking.
pub fn listen_once() -> bool {
    if handler().is_none() || !available() {
        return false;
    }
    crate::konrul::poll_events(LISTEN_WAIT_MS)
}

/// While a handler is set: Konrul's events asked one long-poll after another on a worker, a pause between when the
/// relay isn't there. In the shell, always composed.
#[kompozable]
pub fn RelayWatcher() {
    let on = listening().get();
    LaunchedEffect(on, async move {
        if !on {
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
