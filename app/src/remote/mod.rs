//! Another device's music, as Konrul's `media.list` gives it a page at a time: per device, the tracks loaded so
//! far, how many there are, whether the loading is over (and why it stopped short), and a [`Catalog`] of them that
//! the shared lists show. Each page rebuilds the catalog and publishes it, so the lists fill as pages come.
//!
//! The pages are asked on KompozR's workers (`with_context_background`), never on the UI thread: a call waits up to
//! 25 s. A device is read once per app run; the page's refresh reads it again from offset 0 (Konrul's "look again").
//!
//! [`relay`]: what this Tını says to another device's Tını through Konrul's app-message relay; [`receiver`]: this
//! Tını playing what another one sends it; [`trust`]: which devices may; [`controller`]: this Tını handing music to
//! another one and steering it. [`dispatch`] gives each message to the side it is for; [`wake`] readies them as the
//! app starts, and [`incoming_broadcast`] takes the message Android's broadcast brought.

pub mod controller;
pub mod receiver;
pub mod relay;
pub mod trust;

use crate::konrul::call;
use crate::library::{Catalog, Views};
use kompoz::prelude::*;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use tini_konrul::json::string;
use tini_konrul::{Bye, Message, Page, Reason, RemoteTrack, Side, page, reason};
use tini_library::Library;

/// This Tını ready for other devices' messages from its start, with or without a screen: the relay's messages given
/// to the receiver and the controller, and Konrul's events listened to on a thread of their own. Once; by the app's
/// start (the desktop's program, Android's bridge as it comes), never by a composition.
pub fn wake() {
    receiver::start();
    relay::start_listener();
}

/// A message Konrul brought by Android's broadcast (Tını wasn't running: started by it, maybe with no screen):
/// `device` (the sender's Konrul id), `app` (the sender's app), `body` (JSON text), handled as one read from Konrul's
/// events; the work the screen would do is done without it meanwhile ([`crate::headless`]).
pub fn incoming_broadcast(device: &str, app: &str, body: &str) {
    receiver::start();
    relay::broadcast(device, app, body);
    crate::headless::ensure_running();
}

/// A message from another device's Tını, given to the side it is for (on the relay's thread): what a remote this
/// Tını plays on answers (`state`, `ack`) and a `bye` from a receiver to the controller; what a controller sends
/// (`play`, `control`, `take_back`, its `bye`) to the receiver; a `bye` that doesn't say its side to both (each takes
/// it only from its own peer).
pub fn dispatch(incoming: relay::Incoming) {
    match incoming.message {
        Message::State(_) | Message::Ack(_) | Message::Bye(Bye { from: Some(Side::Receiver) }) => controller::receive(incoming),
        Message::Bye(Bye { from: Some(Side::Controller) }) => receiver::receive(incoming),
        Message::Bye(Bye { from: None }) => {
            controller::receive(incoming.clone());
            receiver::receive(incoming);
        }
        Message::Play(_) | Message::Control(_) | Message::TakeBack => receiver::receive(incoming),
        Message::PlayRemote(r) => crate::open_remote::received(&incoming.device, r),
    }
}

/// A device's music, as far as it was read.
#[derive(Clone)]
pub struct DeviceMusic {
    pub tracks: Vec<RemoteTrack>,
    /// How many tracks the device says it has.
    pub total: usize,
    /// False while pages are still being asked.
    pub done: bool,
    /// Why the loading stopped before `total` (what was read stays).
    pub error: Option<Reason>,
    /// The tracks as the lists show them (made with the tracks, never on the UI thread by the loader).
    pub catalog: Catalog,
}

impl DeviceMusic {
    /// `device`'s music of `tracks`, its catalog made from them.
    pub fn new(device: &str, tracks: Vec<RemoteTrack>, total: usize, done: bool, error: Option<Reason>) -> DeviceMusic {
        let lib = Library::new(tracks.iter().map(RemoteTrack::to_track).collect());
        let views = Views::new(&lib);
        let catalog = Catalog { lib: Arc::new(lib), views: Arc::new(views), device: Some(device.to_string()) };
        DeviceMusic { tracks, total, done, error, catalog }
    }
}

/// Reads `device`'s pages with `fetch` (an offset in, a page or an error code out) from offset 0 until the last
/// one, `publish`ing what was read after each page. An error stops it: what was read stays, with the reason. The next
/// offset is where the asked page ended (the answer's own offset isn't trusted: a wrong one can't make it loop), and
/// an empty page or the total reached ends it.
pub fn load_pages(
    device: &str,
    mut fetch: impl FnMut(usize) -> Result<Page, String>,
    mut publish: impl FnMut(&DeviceMusic),
) -> DeviceMusic {
    let mut tracks: Vec<RemoteTrack> = Vec::new();
    let mut total = 0;
    let mut offset = 0;
    loop {
        match fetch(offset) {
            Ok(p) => {
                total = p.total;
                let next = offset + p.items.len();
                let last = p.items.is_empty() || next >= total;
                tracks.extend(p.items);
                let music = DeviceMusic::new(device, tracks.clone(), total.max(tracks.len()), last, None);
                publish(&music);
                if last {
                    return music;
                }
                offset = next;
            }
            Err(code) => {
                let music = DeviceMusic::new(device, tracks, total, true, Some(reason(&code)));
                publish(&music);
                return music;
            }
        }
    }
}

/// What is known of each device's music (shared, not copied: a device can hold thousands of tracks).
fn music() -> &'static Mutex<HashMap<String, Arc<DeviceMusic>>> {
    static MAP: OnceLock<Mutex<HashMap<String, Arc<DeviceMusic>>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

/// One more each time a device's music changes: what shows it reads it, so it looks again.
fn music_revision() -> &'static MutableState<u64> {
    static STATE: OnceLock<MutableState<u64>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(0))
}

fn known(device: &str) -> Option<Arc<DeviceMusic>> {
    music().lock().unwrap_or_else(|e| e.into_inner()).get(device).cloned()
}

/// `device`'s music as far as it was read; `None` before its first page. Read in a composition, that composition
/// runs again when it changes.
pub fn device_music(device: &str) -> Option<Arc<DeviceMusic>> {
    let _ = music_revision().get();
    known(device)
}

/// Makes `m` what is known of `device`'s music (from any thread; a test's, or the loader's after each page).
pub fn set_device_music(device: &str, m: DeviceMusic) {
    music().lock().unwrap_or_else(|e| e.into_inner()).insert(device.to_string(), Arc::new(m));
    let r = music_revision();
    r.set(r.peek().wrapping_add(1));
}

/// `device`'s catalog: its music's, or an empty one before its first page.
pub fn device_catalog(device: &str) -> Catalog {
    match device_music(device) {
        Some(m) => m.catalog.clone(),
        None => Catalog { lib: Arc::default(), views: Arc::default(), device: Some(device.to_string()) },
    }
}

/// The loaded tracks of `device` with these `ids` (the library's negative ones), in their order; ids not loaded
/// are left out.
pub fn remote_tracks(device: &str, ids: &[i64]) -> Vec<RemoteTrack> {
    let Some(m) = known(device) else { return Vec::new() };
    let by_id: HashMap<i64, &RemoteTrack> =
        m.tracks.iter().map(|t| (tini_konrul::remote_id(&t.device, &t.path), t)).collect();
    ids.iter().filter_map(|id| by_id.get(id).map(|t| (*t).clone())).collect()
}

/// The address `device`'s file at `path` plays from (Konrul's `files.stream`, blocking), or the error code.
pub fn stream_url(device: &str, path: &str) -> Result<String, String> {
    let v = call(
        "files.stream",
        build_json_object(|o| {
            o.put("device", device);
            o.put("path", path);
        }),
    )?;
    string(v.get("url")).map(str::to_string).ok_or_else(|| "bad_answer".to_string())
}

/// The devices whose pages are being asked now (one loading per device at a time).
fn loading() -> &'static Mutex<HashSet<String>> {
    static SET: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    SET.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Whether `device`'s pages are being asked now.
fn is_loading(device: &str) -> bool {
    loading().lock().unwrap_or_else(|e| e.into_inner()).contains(device)
}

/// Marks `device` as loading; false if it is already.
fn begin_loading(device: &str) -> bool {
    loading().lock().unwrap_or_else(|e| e.into_inner()).insert(device.to_string())
}

/// Held by the loader of a device marked loading ([`begin_loading`]): the loading ends when it is dropped, also when
/// the loader panics (or the device would stay "loading" for good, and never be read again).
struct Loading(String);

impl Drop for Loading {
    fn drop(&mut self) {
        loading().lock().unwrap_or_else(|e| e.into_inner()).remove(&self.0);
    }
}

/// Asked reads of a device again: one more for each refresh.
fn refreshes() -> &'static MutableState<u64> {
    static STATE: OnceLock<MutableState<u64>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(0))
}

/// Asks for `device`'s music to be read again from its first page (the page's refresh). Ignored while it loads.
pub fn refresh(device: &str) {
    if is_loading(device) {
        return;
    }
    if let Some(m) = known(device) {
        // (what was read shows until the first page comes, marked as loading)
        let mut again = (*m).clone();
        again.done = false;
        again.error = None;
        set_device_music(device, again);
    }
    let r = refreshes();
    r.set(r.peek().wrapping_add(1));
}

/// One page of `device`'s audio from offset `offset` (blocking).
fn fetch(device: &str, offset: usize) -> Result<Page, String> {
    let v = call(
        "media.list",
        build_json_object(|o| {
            o.put("device", device);
            o.put("kind", "audio");
            o.put("offset", offset);
        }),
    )?;
    page(device, &v).ok_or_else(|| "bad_answer".to_string())
}

/// Reads `device`'s music on a worker when it wasn't read yet in this run, or when a refresh asks. In a device's
/// page.
#[kompozable]
pub fn DeviceLoader(device: String) {
    let asked = refreshes().get();
    LaunchedEffect((device.clone(), asked), async move {
        let before = known(&device);
        // (read in full: not again; an error: tried again each time the page opens)
        if before.as_ref().is_some_and(|m| m.done && m.error.is_none()) {
            return;
        }
        if !begin_loading(&device) {
            return;
        }
        let d = device.clone();
        with_context_background(Dispatchers::IO, move || async move {
            let _loading = Loading(d.clone());
            let kept = before.map(|m| m.tracks.clone()).unwrap_or_default();
            let mut first = true;
            load_pages(&d, |offset| fetch(&d, offset), |m| {
                // (a refresh that fails at once keeps what was read before, with the reason)
                if first && m.tracks.is_empty() && m.error.is_some() && !kept.is_empty() {
                    let total = kept.len();
                    set_device_music(&d, DeviceMusic::new(&d, kept.clone(), total, true, m.error));
                } else {
                    set_device_music(&d, m.clone());
                }
                first = false;
            });
        })
        .await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(device: &str, from: usize, n: usize) -> Vec<RemoteTrack> {
        (from..from + n)
            .map(|i| RemoteTrack {
                device: device.into(),
                item: JsonElement::from(i),
                path: format!("/m/{i}.flac"),
                name: format!("{i}.flac"),
                size: 1,
                title: format!("t{i}"),
                artist: format!("a{}", i % 7),
                album: format!("b{}", i % 13),
                track: 1,
                duration_ms: 1,
                ..Default::default()
            })
            .collect()
    }

    #[test]
    fn pages_stop_at_total_and_on_error() {
        // (250 tracks: pages at 0, 120 and 240, then no more)
        let mut asked = Vec::new();
        let mut published = Vec::new();
        let m = load_pages(
            "d",
            |offset| {
                asked.push(offset);
                Ok(Page { offset, total: 250, items: items("d", offset, 120.min(250 - offset)) })
            },
            |m| published.push((m.tracks.len(), m.done)),
        );
        assert_eq!(asked, vec![0, 120, 240]);
        assert_eq!(published, vec![(120, false), (240, false), (250, true)]);
        assert_eq!((m.tracks.len(), m.total, m.done, m.error), (250, 250, true, None));
        assert_eq!(m.catalog.lib.tracks.len(), 250);
        assert_eq!(m.catalog.device.as_deref(), Some("d"));
        assert_eq!(m.catalog.views.artists.len(), 7);

        // (the second page fails: the first stays, with why)
        let mut asked = Vec::new();
        let m = load_pages(
            "d",
            |offset| {
                asked.push(offset);
                if offset == 0 { Ok(Page { offset, total: 250, items: items("d", 0, 120) }) } else { Err("not_shared".into()) }
            },
            |_| {},
        );
        assert_eq!(asked, vec![0, 120]);
        assert_eq!((m.tracks.len(), m.done, m.error), (120, true, Some(Reason::NotShared)));
        assert_eq!(m.catalog.lib.tracks.len(), 120);
    }

    #[test]
    fn pages_advance_from_the_asked_offset() {
        // (a misbehaving answer always says offset 0: the next page is still asked from where this one ended)
        let mut asked = Vec::new();
        let m = load_pages(
            "d",
            |offset| {
                asked.push(offset);
                if asked.len() > 10 {
                    panic!("looping: {asked:?}");
                }
                Ok(Page { offset: 0, total: 250, items: items("d", offset, 120.min(250 - offset)) })
            },
            |_| {},
        );
        assert_eq!(asked, vec![0, 120, 240]);
        assert_eq!((m.tracks.len(), m.done), (250, true));

        // (a total that is never reached: an empty page ends it)
        let mut asked = Vec::new();
        let m = load_pages(
            "d",
            |offset| {
                asked.push(offset);
                Ok(Page { offset: 0, total: 999, items: if offset == 0 { items("d", 0, 5) } else { Vec::new() } })
            },
            |_| {},
        );
        assert_eq!(asked, vec![0, 5]);
        assert_eq!((m.tracks.len(), m.done, m.error), (5, true, None));
    }

    #[test]
    fn a_panicking_load_is_not_left_loading() {
        assert!(begin_loading("dev-panic"));
        assert!(!begin_loading("dev-panic"));
        let r = std::panic::catch_unwind(|| {
            let _loading = Loading("dev-panic".into());
            panic!("the loader failed");
        });
        assert!(r.is_err());
        assert!(!is_loading("dev-panic"));
        assert!(begin_loading("dev-panic"));
    }

    #[test]
    fn an_empty_device_is_done_at_once() {
        let m = load_pages("d", |offset| Ok(Page { offset, total: 0, items: Vec::new() }), |_| {});
        assert_eq!((m.tracks.len(), m.total, m.done, m.error), (0, 0, true, None));
    }

    #[test]
    fn remote_tracks_by_id_in_order() {
        let tracks = items("dev-rt", 0, 3);
        set_device_music("dev-rt", DeviceMusic::new("dev-rt", tracks.clone(), 3, true, None));
        let ids: Vec<i64> = tracks.iter().map(|t| t.to_track().id).collect();
        let got = remote_tracks("dev-rt", &[ids[2], 5, ids[0]]);
        assert_eq!(got, vec![tracks[2].clone(), tracks[0].clone()]);
        assert!(remote_tracks("nobody", &ids).is_empty());
    }
}
