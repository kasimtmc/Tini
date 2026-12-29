//! The app's way to Konrul: one request line through the bridge, its answer read, and what the UI shows of it (the
//! devices, or why there are none). Every call blocks (up to 25 s on Android): run it on a worker, never on the UI
//! thread.
//!
//! Konrul's `events` are asked by one long-poll at a time, whoever asks: the relay's listener ([`poll_events`]) or a
//! transfer waiting for its `files.got` ([`take_event`]). In every answer the `apps.message` events go to the relay,
//! queued for its own thread (never handled under the lock, nor on a transfer's thread); the others, whoever asked,
//! are kept a while for whoever looks for them.

use crate::platform::bridge;
use kompoz::prelude::*;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tini_konrul::json::string;
use tini_konrul::{Device, Reason, answer, devices, reason, request_line};

/// Calls Konrul's `method`: its result, or its error code (`not_running` when there is no Konrul to ask).
pub fn call(method: &str, params: impl Into<JsonElement>) -> Result<JsonElement, String> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let line = request_line(NEXT.fetch_add(1, Ordering::Relaxed), method, params);
    let Some(back) = bridge().konrul_call(&line) else {
        // (Konrul gone: the next one is asked anew what it can do)
        crate::remote::relay::forget();
        return Err("not_running".to_string());
    };
    answer(&back)
}

/// Konrul's events that came to the relay's listener, kept for whoever looks for them: up to this many (the oldest
/// go), for this long (an event nobody looked for by then never will be).
const MAX_KEPT: usize = 200;
const KEEP_FOR: Duration = Duration::from_secs(30);

/// The events kept (not `apps.message`: those go to the relay) with when they came, and a signal when an `events`
/// ask ends.
struct Kept {
    events: Mutex<VecDeque<(Instant, JsonElement)>>,
    changed: Condvar,
}

fn kept() -> &'static Kept {
    static KEPT: OnceLock<Kept> = OnceLock::new();
    KEPT.get_or_init(|| Kept { events: Mutex::new(VecDeque::new()), changed: Condvar::new() })
}

/// Held while an `events` ask runs: one at a time.
static POLLING: Mutex<()> = Mutex::new(());

/// Asks Konrul's `events` once, waiting up to `wait_ms` while there are none (blocking): its `apps.message` events go
/// to the relay, the others are kept for [`take_event`]. False when Konrul couldn't be asked. Waits for an ask
/// already running to end first.
pub fn poll_events(wait_ms: u64) -> bool {
    let one = POLLING.lock().unwrap_or_else(|e| e.into_inner());
    let (asked, messages, others) = ask_events(wait_ms);
    let k = kept();
    keep(&mut k.events.lock().unwrap_or_else(|e| e.into_inner()), others);
    k.changed.notify_all();
    // (queued for the relay's thread before the next ask can start: the order kept; never handled here)
    messages.iter().for_each(crate::remote::relay::deliver);
    drop(one);
    asked
}

/// `others` kept, the ones kept too long (or too many) let go.
fn keep(events: &mut VecDeque<(Instant, JsonElement)>, others: Vec<JsonElement>) {
    let now = Instant::now();
    events.retain(|(at, _)| now.duration_since(*at) < KEEP_FOR);
    events.extend(others.into_iter().map(|e| (now, e)));
    while events.len() > MAX_KEPT {
        events.pop_front();
    }
}

/// One `events` ask (its caller holds [`POLLING`]): whether Konrul was asked, its `apps.message` events (for
/// [`crate::remote::relay::deliver`]), and the other events.
fn ask_events(wait_ms: u64) -> (bool, Vec<JsonElement>, Vec<JsonElement>) {
    let answer = call(
        crate::remote::relay::EVENTS,
        build_json_object(|o| {
            o.put("wait_ms", wait_ms);
        }),
    );
    let asked = answer.is_ok();
    let list = match answer {
        Ok(JsonElement::Array(list)) => list.to_vec(),
        _ => Vec::new(),
    };
    let (messages, others): (Vec<JsonElement>, Vec<JsonElement>) =
        list.into_iter().partition(|e| string(e.get("event")) == Some(crate::remote::relay::MESSAGE_EVENT));
    (asked, messages, others)
}

/// The first event `wanted` picks: one the relay's listener kept, else from `events` asked here (at most `asks`
/// times, within `wait`; the rest of those answers is kept as the listener's is, for another download's wait). While the listener's
/// ask runs, its answer is waited for instead. `None` if none came. Blocking.
pub fn take_event(wanted: impl Fn(&JsonElement) -> bool, wait: Duration, asks: u32) -> Option<JsonElement> {
    let k = kept();
    let until = Instant::now() + wait;
    let mut asked = 0;
    let mut events = k.events.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        let now = Instant::now();
        events.retain(|(at, _)| now.duration_since(*at) < KEEP_FOR);
        if let Some(i) = events.iter().position(|(_, e)| wanted(e)) {
            return events.remove(i).map(|(_, e)| e);
        }
        let left = until.saturating_duration_since(now);
        if left.is_zero() || asked >= asks {
            return None;
        }
        let one = match POLLING.try_lock() {
            Ok(one) => Some(one),
            // (a lock left by a panic is taken over)
            Err(std::sync::TryLockError::Poisoned(p)) => Some(p.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => None,
        };
        match one {
            Some(one) => {
                drop(events);
                asked += 1;
                let (_, messages, mut others) = ask_events(left.as_millis().max(1) as u64);
                let found = others.iter().position(|e| wanted(e)).map(|i| others.remove(i));
                // (the rest kept for whoever looks for them: another download's files.got)
                events = k.events.lock().unwrap_or_else(|e| e.into_inner());
                keep(&mut events, others);
                drop(events);
                k.changed.notify_all();
                // (to the relay's thread, never handled on the transfer's)
                messages.iter().for_each(crate::remote::relay::deliver);
                drop(one);
                if found.is_some() {
                    return found;
                }
                events = k.events.lock().unwrap_or_else(|e| e.into_inner());
            }
            // (the listener's ask runs: its end is told)
            None => {
                events = k.changed.wait_timeout(events, left).unwrap_or_else(|e| e.into_inner()).0;
            }
        }
    }
}

/// What the app knows of Konrul.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KonrulState {
    /// Not asked yet.
    Unknown,
    /// It can't give the devices, and why.
    Missing(Reason),
    /// The paired devices (maybe none).
    Ready(Vec<Device>),
}

/// Asks Konrul for the paired devices (blocking).
pub fn read_devices() -> KonrulState {
    match call("devices", JsonObject::default()) {
        Ok(v) => KonrulState::Ready(devices(&v)),
        Err(code) => KonrulState::Missing(reason(&code)),
    }
}

fn state() -> &'static MutableState<KonrulState> {
    static STATE: OnceLock<MutableState<KonrulState>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(KonrulState::Unknown))
}

/// What the app knows of Konrul (a state: the UI follows it).
pub fn konrul_state() -> KonrulState {
    state().get()
}

/// Sets what the app knows of Konrul (from any thread).
pub fn set_konrul_state(s: KonrulState) {
    state().set(s);
}

/// Asks Konrul for the devices once the platform is there, and says how many came (a count only: no names). In the
/// app's root, once; the Devices tab and a device's page keep it fresh after (`KonrulWatcher`).
#[kompozable]
pub fn KonrulLoader() {
    let ready = crate::library::status().checked;
    LaunchedEffect(ready, async move {
        if !ready {
            return;
        }
        let state = with_context_background(Dispatchers::IO, || async { read_devices() }).await;
        match &state {
            KonrulState::Ready(list) => bridge().log(&format!("konrul: {} devices", list.len())),
            KonrulState::Missing(why) => bridge().log(&format!("konrul: missing ({why:?})")),
            KonrulState::Unknown => {}
        }
        set_konrul_state(state);
        crate::paste::refresh();
    });
}
