//! The one transfer running through Konrul (a download to this phone, or a send from it): what
//! it is, its latest row, and the watcher that asks `transfers` every 500 ms until it ends and then says how it
//! ended. One at a time: while one runs, nothing starts another. Every call to Konrul is on a worker.

use crate::konrul::call;
use crate::platform::bridge;
use crate::ui::shell::{Message, notify};
use kompoz::prelude::*;
use serde_json::json;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use tini_konrul::{Transfer, TransferState, find_transfer, got_paths};

/// This many polls in a row without an answer or without the transfer's row (Konrul restarted, the device is gone):
/// the transfer is given up (3 s).
const MAX_MISSES: u32 = 6;

/// The polls in a row that found nothing.
static MISSES: AtomicU32 = AtomicU32::new(0);

/// What the running transfer is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Files of another device, to this phone's Music/Tını.
    Download,
    /// This phone's file to another device.
    Send,
}

/// The transfer running now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    pub kind: Kind,
    /// Konrul's transfer id; empty while Konrul is still being asked to start it.
    pub id: String,
    /// Its latest row, once seen.
    pub transfer: Option<Transfer>,
}

fn state() -> &'static MutableState<Option<Running>> {
    static STATE: OnceLock<MutableState<Option<Running>>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(None))
}

/// The transfer running now, if any (a state: the UI follows it).
pub fn running() -> Option<Running> {
    state().get()
}

/// Follows transfer `id` of `kind`, started elsewhere (a send's), unless one runs already.
pub fn follow(kind: Kind, id: &str) -> bool {
    begin(Running { kind, id: id.to_string(), transfer: None })
}

/// Makes `r` the running transfer, unless one is running.
fn begin(r: Running) -> bool {
    let st = state();
    if st.peek().is_some() {
        return false;
    }
    MISSES.store(0, Ordering::Relaxed);
    st.set(Some(r));
    true
}

/// Downloads `paths` of `device` into the phone's Music/Tını: Konrul is asked on a worker; nothing starts while a
/// transfer runs.
pub fn download(device: &str, paths: Vec<String>) {
    if !begin(Running { kind: Kind::Download, id: String::new(), transfer: None }) {
        return;
    }
    let device = device.to_string();
    std::thread::spawn(move || start_download(&device, &paths));
}

/// Asks `files.get` (blocking) and follows the transfer it starts; or says why it didn't.
fn start_download(device: &str, paths: &[String]) {
    let Some(dest) = bridge().music_dir() else {
        state().set(None);
        notify(Message::TransferFailed(String::new()));
        return;
    };
    let params = json!({ "device": device, "paths": paths, "dest": dest.to_string_lossy() });
    match call("files.get", params) {
        Ok(v) => match v.get("transfer_id").and_then(serde_json::Value::as_str) {
            Some(id) => state().set(Some(Running { kind: Kind::Download, id: id.to_string(), transfer: None })),
            None => failed("bad_answer"),
        },
        Err(code) => failed(&code),
    }
}

/// Ends the running transfer as failed. Konrul's error code isn't text for the user: it goes to the log, and the
/// message says it plainly.
fn failed(code: &str) {
    bridge().log(&format!("transfer: failed ({code})"));
    state().set(None);
    notify(Message::TransferFailed(String::new()));
}

/// Cancels the running transfer (Konrul's `cancel`, on a worker); the watcher sees it end.
pub fn cancel() {
    let Some(r) = running().filter(|r| !r.id.is_empty()) else { return };
    std::thread::spawn(move || {
        // (Konrul can't be asked: the transfer is let go here, or the bar would stay for good)
        if call("cancel", json!({ "transfer_id": r.id })).is_err() && running().is_some_and(|now| now.id == r.id) {
            state().set(None);
        }
    });
}

/// Asks Konrul once (blocking) how the running transfer is: its row is kept; when it ended it is no longer
/// running, and what its end says is said ([`finish`]).
pub fn poll() {
    let Some(r) = running().filter(|r| !r.id.is_empty()) else { return };
    let row = call("transfers", json!({})).ok().and_then(|all| find_transfer(&all, &r.id));
    let Some(t) = row else {
        if MISSES.fetch_add(1, Ordering::Relaxed) + 1 >= MAX_MISSES && running().is_some_and(|now| now.id == r.id) {
            MISSES.store(0, Ordering::Relaxed);
            failed("lost");
        }
        return;
    };
    MISSES.store(0, Ordering::Relaxed);
    if t.is_finished() {
        // (the bar goes first, then the message)
        if running().is_some_and(|now| now.id == r.id) {
            state().set(None);
        }
        finish(r.kind, &t);
    } else {
        state().set(Some(Running { transfer: Some(t), ..r }));
    }
}

/// Says how a finished transfer ended. A download that is done is scanned into the music library first.
fn finish(kind: Kind, t: &Transfer) {
    match (kind, t.state) {
        (_, TransferState::Cancelled) => {}
        (Kind::Download, TransferState::Done) => {
            let paths = call("events", json!({ "wait_ms": 0 })).ok().and_then(|e| got_paths(&e, &t.id)).unwrap_or_default();
            bridge().scan_files(&paths);
            let music = bridge().music_dir();
            let here = !paths.is_empty()
                && music.is_some_and(|m| paths.iter().all(|p| std::path::Path::new(p).starts_with(&m)));
            notify(if here { Message::Downloaded } else { Message::SavedInKonrul });
        }
        (Kind::Download, _) => notify(Message::TransferFailed(t.error.clone().unwrap_or_default())),
        (Kind::Send, TransferState::Done) => notify(Message::Sent(device_name(&t.device))),
        (Kind::Send, _) => notify(Message::TransferFailed(t.error.clone().unwrap_or_default())),
    }
}

/// Device `id`'s name as Konrul gave it; its id while it is unknown, and Konrul's own name when it isn't said.
fn device_name(id: &str) -> String {
    match crate::konrul::konrul_state() {
        crate::konrul::KonrulState::Ready(list) => list.into_iter().find(|d| d.id == id).map(|d| d.name),
        _ => None,
    }
    .unwrap_or_else(|| if id.is_empty() { "Konrul".to_string() } else { id.to_string() })
}

/// While a transfer runs: asks `transfers` every 500 ms until it ends. In the shell, always composed.
#[kompozable]
pub fn TransferWatcher() {
    let id = running().map(|r| r.id).filter(|id| !id.is_empty());
    LaunchedEffect(id.clone(), async move {
        if id.is_none() {
            return;
        }
        while running().is_some_and(|r| Some(&r.id) == id.as_ref()) {
            delay(500).await;
            with_context_background(Dispatchers::IO, || async { poll() }).await;
        }
    });
}
