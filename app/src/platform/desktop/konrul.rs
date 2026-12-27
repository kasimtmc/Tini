//! Konrul on the desktop: its local socket (`$XDG_RUNTIME_DIR/airlink-api.sock`, else `/tmp/airlink-api-<uid>.sock`
//! as Konrul's own `api_server.rs` names it), one JSON line a request and one line an answer. Konrul tells Tını by its
//! program's name (`tini`, `plyground-tini`): no hello is needed.
//!
//! One connection is kept, as Konrul's Linux side tells some things only on the connection that asked: a download's
//! `files.got` comes as a line of its own (no `id`) on the connection of its `files.get`. Those lines are kept here
//! (the last 200) and given to an `events` request, which this side answers itself as Konrul's Android provider
//! does; every other line is the answer of the request with its `id`. A connection that went (Konrul restarted) is
//! made again at the next request.

use kompoz::prelude::Json;
use tini_konrul::json::{signed, string};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How long a request waits for its answer (Android's too).
pub const TIMEOUT: Duration = Duration::from_secs(25);

/// The wait in milliseconds (a test's shorter one: [`set_timeout`]).
static TIMEOUT_MS: AtomicU64 = AtomicU64::new(25_000);

/// A test's shorter wait for an answer.
#[doc(hidden)]
pub fn set_timeout(t: Duration) {
    TIMEOUT_MS.store(t.as_millis() as u64, Ordering::SeqCst);
}

fn timeout() -> Duration {
    Duration::from_millis(TIMEOUT_MS.load(Ordering::SeqCst))
}

/// Where Konrul listens (whether it does or not).
pub fn socket_path() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR").filter(|r| !r.is_empty()) {
        Some(r) => PathBuf::from(r).join("airlink-api.sock"),
        None => PathBuf::from(format!("/tmp/airlink-api-{}.sock", uid())),
    }
}

#[cfg(target_os = "linux")]
fn uid() -> u32 {
    // SAFETY: getuid has no preconditions and can't fail.
    unsafe { libc::getuid() }
}

#[cfg(not(target_os = "linux"))]
fn uid() -> u32 {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(crate::platform::desktop::home()).map(|m| m.uid()).unwrap_or(0)
}

/// Konrul's events not asked for yet are kept up to this many (the oldest go).
const MAX_EVENTS: usize = 200;

/// What came on a connection: answers by their request's id (as JSON), the events not asked for yet.
#[derive(Default)]
struct Inbox {
    answers: HashMap<String, String>,
    events: VecDeque<String>,
    /// The connection went (Konrul closed it, or it broke).
    gone: bool,
}

struct Shared {
    inbox: Mutex<Inbox>,
    changed: Condvar,
}

impl Shared {
    fn inbox(&self) -> std::sync::MutexGuard<'_, Inbox> {
        self.inbox.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The connection kept: its socket's path, its writing end, what its reader keeps.
struct Connection {
    path: PathBuf,
    stream: std::os::unix::net::UnixStream,
    shared: Arc<Shared>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        // (its reader ends with it)
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

static CONNECTION: Mutex<Option<Connection>> = Mutex::new(None);

/// Connects to `path`; a thread reads its lines into its inbox until it goes.
fn connect(path: PathBuf) -> Option<Connection> {
    let stream = std::os::unix::net::UnixStream::connect(&path).ok()?;
    let read = stream.try_clone().ok()?;
    let shared = Arc::new(Shared { inbox: Mutex::new(Inbox::default()), changed: Condvar::new() });
    let theirs = shared.clone();
    std::thread::Builder::new()
        .name("konrul-socket".into())
        .spawn(move || read_lines(read, &theirs))
        .ok()?;
    Some(Connection { path, stream, shared })
}

/// A connection's lines, each an answer (it has an `id`) or an event, kept until the connection goes.
fn read_lines(read: std::os::unix::net::UnixStream, shared: &Shared) {
    use std::io::BufRead;
    let mut lines = std::io::BufReader::new(read);
    let mut line = String::new();
    loop {
        line.clear();
        match lines.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let l = line.trim_end_matches(['\n', '\r']);
                let Ok(v) = Json.try_parse_to_json_element(l) else { continue };
                let mut inbox = shared.inbox();
                match v.get("id") {
                    Some(id) => {
                        inbox.answers.insert(id.to_string(), l.to_string());
                    }
                    None => {
                        inbox.events.push_back(l.to_string());
                        while inbox.events.len() > MAX_EVENTS {
                            inbox.events.pop_front();
                        }
                    }
                }
                drop(inbox);
                shared.changed.notify_all();
            }
        }
    }
    shared.inbox().gone = true;
    shared.changed.notify_all();
}

/// The connection's shared side, connected now if there was none (or it went, or Konrul's socket moved);
/// `fresh` drops the one there was first.
fn shared(fresh: bool) -> Option<(Arc<Shared>, std::os::unix::net::UnixStream)> {
    let path = socket_path();
    let mut c = CONNECTION.lock().unwrap_or_else(|e| e.into_inner());
    let stale = c.as_ref().is_none_or(|c| fresh || c.path != path || c.shared.inbox().gone);
    if stale {
        *c = None;
        *c = Some(connect(path)?);
    }
    let c = c.as_ref()?;
    Some((c.shared.clone(), c.stream.try_clone().ok()?))
}

/// One request line and its answer line; `None` when Konrul can't be asked (no socket, nobody listening), the
/// connection went before the answer, or no answer came within 25 s. Blocks: never on the UI thread.
pub fn call(line: &str) -> Option<String> {
    let request = Json.try_parse_to_json_element(line).ok()?;
    let id = request.get("id").cloned().unwrap_or_default().to_string();
    let wait = timeout();
    if string(request.get("method")) == Some("events") {
        let ms = signed(request.get("params").and_then(|p| p.get("wait_ms"))).unwrap_or(0).max(0) as u64;
        return events(&id, Duration::from_millis(ms).min(wait));
    }
    // (a connection Konrul closed meanwhile fails at its write: once more on a new one)
    let (shared, stream) = [false, true].into_iter().find_map(|fresh| {
        let (shared, mut stream) = shared(fresh)?;
        shared.inbox().answers.remove(&id);
        let _ = stream.set_write_timeout(Some(wait));
        write_line(&mut stream, line).ok()?;
        Some((shared, stream))
    })?;
    drop(stream);
    let until = Instant::now() + wait;
    let mut inbox = shared.inbox();
    loop {
        if let Some(answer) = inbox.answers.remove(&id) {
            return Some(answer);
        }
        let now = Instant::now();
        if inbox.gone || now >= until {
            return None;
        }
        inbox = shared.changed.wait_timeout(inbox, until - now).unwrap_or_else(|e| e.into_inner()).0;
    }
}

/// A line written whole (two requests of two workers never mixed on the connection).
fn write_line(stream: &mut std::os::unix::net::UnixStream, line: &str) -> std::io::Result<()> {
    use std::io::Write;
    static WRITING: Mutex<()> = Mutex::new(());
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let mut bytes = Vec::with_capacity(line.len() + 1);
    bytes.extend_from_slice(line.as_bytes());
    bytes.push(b'\n');
    stream.write_all(&bytes)?;
    stream.flush()
}

/// The events the connection got since the last ask, waited for up to `wait` while there are none: an answer as
/// Konrul's Android provider gives it (`{"id":…,"result":[…]}`).
fn events(id: &str, wait: Duration) -> Option<String> {
    let (shared, _) = shared(false)?;
    let until = Instant::now() + wait;
    let mut inbox = shared.inbox();
    loop {
        let now = Instant::now();
        if !inbox.events.is_empty() || inbox.gone || now >= until {
            let events: Vec<String> = inbox.events.drain(..).collect();
            return Some(format!("{{\"id\":{id},\"result\":[{}]}}", events.join(",")));
        }
        inbox = shared.changed.wait_timeout(inbox, until - now).unwrap_or_else(|e| e.into_inner()).0;
    }
}
