//! The one transfer running through Konrul (a download to this phone, or a send from it): what
//! it is, its latest row, and the watcher that asks `transfers` every 500 ms until it ends and then says how it
//! ended. One at a time: while one runs, nothing starts another. Every call to Konrul is on one of KompozR's
//! workers ([`on_worker`]): they live as long as the app, so a thread attached to the JVM for a bridge call never
//! ends attached (ART aborts the app when one does).

use crate::konrul::call;
use crate::platform::bridge;
use crate::ui::shell::{Message, notify};
use kompoz::prelude::*;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use tini_konrul::json::string;
use tini_konrul::{Transfer, TransferState, find_transfer, got_paths};

/// This many polls in a row without an answer or without the transfer's row (Konrul restarted, the device is gone):
/// the transfer is given up (3 s).
const MAX_MISSES: u32 = 6;

/// The polls in a row that found nothing.
static MISSES: AtomicU32 = AtomicU32::new(0);

/// How long a finished download waits for Konrul's `files.got` event (it may come a moment after the row says done).
const GOT_WAIT_MS: u64 = 3_000;

/// At most this many `events` asks for it (an answer comes early with other events, or with none).
const GOT_ASKS: u32 = 10;

/// Runs `work` on one of KompozR's workers (never a thread of its own). A panic in it is caught: the worker lives on.
fn on_worker(work: impl FnOnce() + Send + 'static) {
    kompoz::coroutines::run_in_background(move || {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
    });
}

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
    /// The file Tını asked for (a download's): Konrul's row names only a file it sends.
    pub asked: String,
}

impl Running {
    /// The file it moves: Konrul's name for it, else the one Tını asked for.
    pub fn name(&self) -> String {
        match self.transfer.as_ref().map(|t| t.name.as_str()).filter(|n| !n.is_empty()) {
            Some(n) => n.to_string(),
            None => self.asked.clone(),
        }
    }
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
    begin(Running { kind, id: id.to_string(), transfer: None, asked: String::new() })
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
    let asked = paths
        .first()
        .and_then(|p| std::path::Path::new(p).file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !begin(Running { kind: Kind::Download, id: String::new(), transfer: None, asked }) {
        return;
    }
    let device = device.to_string();
    on_worker(move || start_download(&device, &paths));
}

/// Asks `files.get` (blocking) and follows the transfer it starts; or says why it didn't.
fn start_download(device: &str, paths: &[String]) {
    let Some(dest) = bridge().music_dir() else {
        state().set(None);
        notify(Message::TransferFailed(String::new()));
        return;
    };
    let params = build_json_object(|o| {
        o.put("dest", dest.to_string_lossy().as_ref());
        o.put("device", device);
        o.put("paths", paths.iter().collect::<JsonArray>());
    });
    match call("files.get", params) {
        Ok(v) => match string(v.get("transfer_id")) {
            Some(id) => {
                let asked = state().peek().map(|r| r.asked).unwrap_or_default();
                state().set(Some(Running { kind: Kind::Download, id: id.to_string(), transfer: None, asked }));
            }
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
    on_worker(move || {
        let params = build_json_object(|o| {
            o.put("transfer_id", r.id.as_str());
        });
        // (Konrul can't be asked: the transfer is let go here, or the bar would stay for good)
        if call("cancel", params).is_err() && running().is_some_and(|now| now.id == r.id) {
            state().set(None);
        }
    });
}

/// Asks Konrul once (blocking) how the running transfer is: its row is kept; when it ended it is no longer
/// running, and what its end says is said ([`finish`]).
pub fn poll() {
    let Some(r) = running().filter(|r| !r.id.is_empty()) else { return };
    let row = call("transfers", JsonObject::default()).ok().and_then(|all| find_transfer(&all, &r.id));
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
        let name = Running { transfer: Some(t.clone()), ..r.clone() }.name();
        finish(r.kind, &t, &name);
    } else {
        state().set(Some(Running { transfer: Some(t), ..r }));
    }
}

/// The final paths of download `id`, from Konrul's `files.got` event: asked for up to [`GOT_WAIT_MS`] (blocking),
/// as the event may not be queued yet when the row says done. `None` if it never came. The `events` asks are shared
/// with the relay's listener ([`crate::konrul::take_event`]): a `files.got` in its answer is kept for this.
pub fn wait_for_got(id: &str) -> Option<Vec<String>> {
    let wanted = |e: &JsonElement| string(e.get("event")) == Some("files.got") && string(e.get("transfer_id")) == Some(id);
    let event = crate::konrul::take_event(wanted, std::time::Duration::from_millis(GOT_WAIT_MS), GOT_ASKS)?;
    got_paths(&JsonArray::new([event]).into(), id)
}

/// Says how a finished transfer ended. A download that is done is scanned into the music library first: the paths
/// Konrul says it saved, or (it never said) the file's `name` in Music/Tını, where it was asked to go.
fn finish(kind: Kind, t: &Transfer, name: &str) {
    match (kind, t.state) {
        (_, TransferState::Cancelled) => {}
        (Kind::Download, TransferState::Done) => {
            let music = bridge().music_dir();
            let (paths, here) = match wait_for_got(&t.id) {
                Some(paths) => {
                    let here = !paths.is_empty()
                        && music.is_some_and(|m| paths.iter().all(|p| std::path::Path::new(p).starts_with(&m)));
                    (paths, here)
                }
                None => {
                    bridge().log("transfer: no files.got; scanning the name in Music/Tını");
                    let named = music.filter(|_| !name.is_empty()).map(|m| m.join(name).to_string_lossy().into_owned());
                    (named.into_iter().collect(), true)
                }
            };
            bridge().scan_files(&paths);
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
