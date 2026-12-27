//! Another Konrul device's songs played on Raf's word: Raf sends the Tını on its own device a `play_remote` through
//! Konrul's app-message relay (`apps.send` with `open`, so Konrul starts Tını if it isn't running), with the device
//! the songs are on and that device's own paths; Tını streams them as it does any remote track (Konrul's
//! `files.stream`), not a copy of the file. Taken only from Raf ([`crate::remote::relay`]'s delivery) and only from
//! this device ([`received`]).
//!
//! What is asked replaces the queue and plays once the library was read (else the saved queue restored then would
//! take its place): with the screen by [`RemoteOpener`], without it by [`crate::headless`]. On Android Tını plays in
//! the background meanwhile, its foreground service kept while it plays what was asked ([`follow`]). Nothing of it is
//! logged but how many songs.

use crate::platform::bridge;
use crate::player::{Player, player};
use kompoz::prelude::*;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use tini_konrul::{PlayRemote, RemoteTrack};

/// Songs of one device to play: its Konrul id, its own paths in queue order, the one to start with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteOpen {
    pub device: String,
    pub paths: Vec<String>,
    pub index: usize,
}

impl RemoteOpen {
    /// One with `device` and at least one path (empty ones left out), its index in the list (else the first).
    pub fn new(device: &str, paths: Vec<String>, index: usize) -> Option<RemoteOpen> {
        let paths: Vec<String> = paths.into_iter().filter(|p| !p.is_empty()).collect();
        if device.is_empty() || paths.is_empty() {
            return None;
        }
        let index = if index < paths.len() { index } else { 0 };
        Some(RemoteOpen { device: device.to_string(), paths, index })
    }

    /// Its songs as remote tracks: named by the path's last part until their tags are read.
    pub fn tracks(&self) -> Vec<RemoteTrack> {
        self.paths
            .iter()
            .map(|path| RemoteTrack {
                device: self.device.clone(),
                path: path.clone(),
                name: path.rsplit(['/', '\\']).next().unwrap_or(path).to_string(),
                ..RemoteTrack::default()
            })
            .collect()
    }
}

/// The last one asked and not played yet, with its number (a state: [`RemoteOpener`] follows it).
fn pending() -> &'static MutableState<Option<(u64, RemoteOpen)>> {
    static STATE: OnceLock<MutableState<Option<(u64, RemoteOpen)>>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(None))
}

/// The one asked and not played yet, if any.
pub fn pending_open() -> Option<RemoteOpen> {
    pending().peek().map(|(_, open)| open)
}

/// Asks for `open` to be played (a later one before it played takes its place).
pub fn request(open: RemoteOpen) {
    let n = pending().peek().map_or(1, |(n, _)| n + 1);
    pending().set(Some((n, open)));
}

/// Whether Tını asked the platform to keep it while it plays what was asked (Android's foreground service).
static SERVING: AtomicBool = AtomicBool::new(false);

/// Raf's `play_remote` from `from` (the sender's Konrul id), on the relay's thread: asked to be played when `from` is
/// this device (blocking: Konrul may be asked its id), else dropped.
pub fn received(from: &str, r: PlayRemote) {
    if crate::remote::relay::own_device().as_deref() != Some(from) {
        bridge().log("open: a play_remote from another device dropped");
        return;
    }
    let Some(open) = RemoteOpen::new(&r.device, r.paths, r.index) else { return };
    bridge().log(&format!("open: {} songs of another device asked to play", open.paths.len()));
    request(open);
    if !SERVING.swap(true, Ordering::Relaxed) {
        bridge().serve(true);
    }
    crate::headless::ensure_running();
}

/// Whether there is work for Tını without its screen: one asked and not played, or it playing.
pub fn busy() -> bool {
    pending().peek().is_some() || SERVING.load(Ordering::Relaxed)
}

/// Plays `open` on `p` in place of its queue: here, or on the device Tını sends its music to (as a tap does).
pub fn play(p: &Player, open: &RemoteOpen) {
    let ids: Vec<i64> = open.paths.iter().map(|path| tini_konrul::remote_id(&open.device, path)).collect();
    p.know(open.tracks());
    if crate::remote::controller::play_here() {
        p.queue_list(ids, open.index);
        crate::remote::controller::play_there(p);
    } else {
        p.play_list(ids, open.index);
    }
}

/// Plays on `p` what was asked, once the library was read (else nothing yet): whether it did. On the player's
/// thread.
pub fn apply(p: &Player) -> bool {
    if !crate::library::status().checked {
        return false;
    }
    let Some((_, open)) = pending().peek() else { return false };
    pending().set(None);
    play(p, &open);
    true
}

/// Lets the platform go once `p` no longer plays what was asked (paused, ended, or another queue stopped): its
/// foreground service then stays only for a controller. On the player's thread.
pub fn follow(p: &Player) {
    if pending().peek().is_some() || p.is_playing() || !SERVING.swap(false, Ordering::Relaxed) {
        return;
    }
    if crate::remote::receiver::controller().is_none() {
        bridge().serve(false);
    }
}

/// Plays what was asked once the library was read, and follows it as it plays. In the root.
#[kompozable]
pub fn RemoteOpener() {
    let checked = crate::library::status().checked;
    let asked = pending().get().map(|(n, _)| n);
    let p = player();
    let (revision, playing) = (p.revision(), p.is_playing());
    LaunchedEffect((checked, asked, revision, playing), async move {
        let p = player();
        if apply(p) {
            crate::ui::shell::drain_notices();
        }
        follow(p);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_index_outside_the_list_starts_at_the_first() {
        let open = RemoteOpen::new("p1", vec!["/m/a.mp3".into()], 5).unwrap();
        assert_eq!(open.index, 0);
    }

    #[test]
    fn empty_paths_are_left_out() {
        let open = RemoteOpen::new("p1", vec![String::new(), "/m/a.mp3".into()], 0).unwrap();
        assert_eq!(open.paths, vec!["/m/a.mp3".to_string()]);
        assert_eq!(RemoteOpen::new("p1", vec![String::new()], 0), None);
        assert_eq!(RemoteOpen::new("", vec!["/m/a.mp3".into()], 0), None);
    }

    #[test]
    fn its_tracks_are_named_by_the_path_s_last_part() {
        let open = RemoteOpen::new("p1", vec!["/storage/Music/Song One.flac".into()], 0).unwrap();
        let t = &open.tracks()[0];
        assert_eq!((t.device.as_str(), t.path.as_str(), t.name.as_str()), ("p1", "/storage/Music/Song One.flac", "Song One.flac"));
        assert_eq!(t.to_track().title, "Song One");
    }
}
