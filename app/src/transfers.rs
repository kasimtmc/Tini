//! The one transfer running through Konrul (a download to this phone; Task 7's send follows the same way): what
//! it is, its latest row, and the watcher that asks `transfers` every 500 ms until it ends and then says how it
//! ended. One at a time: while one runs, nothing starts another. Every call to Konrul is on a worker.

use crate::konrul::call;
use crate::platform::bridge;
use crate::ui::shell::{Message, notify};
use kompoz::prelude::*;
use serde_json::json;
use std::sync::OnceLock;
use tini_konrul::{Transfer, TransferState, find_transfer, got_paths};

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

fn failed(why: &str) {
    state().set(None);
    notify(Message::TransferFailed(why.to_string()));
}

/// Cancels the running transfer (Konrul's `cancel`, on a worker); the watcher sees it end.
pub fn cancel() {
    let Some(r) = running().filter(|r| !r.id.is_empty()) else { return };
    std::thread::spawn(move || {
        let _ = call("cancel", json!({ "transfer_id": r.id }));
    });
}

/// Asks Konrul once (blocking) how the running transfer is: its row is kept; when it ended it is no longer
/// running, and what its end says is said ([`finish`]).
pub fn poll() {
    let Some(r) = running().filter(|r| !r.id.is_empty()) else { return };
    let Ok(all) = call("transfers", json!({})) else { return };
    let Some(t) = find_transfer(&all, &r.id) else { return };
    if t.is_finished() {
        finish(r.kind, &t);
        // (only if it is still this one that runs)
        if running().is_some_and(|now| now.id == r.id) {
            state().set(None);
        }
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
        // (a send's end is told by Task 7)
        (Kind::Send, _) => {}
    }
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
