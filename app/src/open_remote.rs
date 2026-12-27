//! Another Konrul device's songs played from another app's word (Raf's): the device and its own paths, which Tını
//! streams as it does any remote track (Konrul's `files.stream`), not a copy of the file. On the desktop a command
//! line, the first launch's or a later one's (handed to the running Tını):
//!
//! ```text
//! tini --konrul-device <id> --konrul-path <path> [--konrul-path <path> ...] [--konrul-index N]
//! ```
//!
//! On Android the `com.plyg.tini.action.PLAY_REMOTE` activity's extras (`PlayRemoteActivity`, only apps holding
//! AIRLINK_API may start it). What is asked replaces the queue and plays, once the library was read (else the saved
//! queue restored then would take its place). Nothing of it is logged but how many songs.

use crate::player::{Player, player};
use kompoz::prelude::*;
use std::sync::OnceLock;
use tini_konrul::RemoteTrack;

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

/// What a command line asks (`args` with the program first, as `std::env::args`), if it asks for one.
pub fn from_args(args: &[String]) -> Option<RemoteOpen> {
    let (mut device, mut paths, mut index) = (String::new(), Vec::new(), 0usize);
    let mut it = args.iter().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--konrul-device" => device = it.next()?.clone(),
            "--konrul-path" => paths.push(it.next()?.clone()),
            "--konrul-index" => index = it.next()?.parse().ok()?,
            _ => {}
        }
    }
    RemoteOpen::new(&device, paths, index)
}

/// The last one asked and not played yet, with its number (a state: [`RemoteOpener`] follows it).
fn pending() -> &'static MutableState<Option<(u64, RemoteOpen)>> {
    static STATE: OnceLock<MutableState<Option<(u64, RemoteOpen)>>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(None))
}

/// Asks for `open` to be played (a later one before it played takes its place). On the UI thread.
pub fn request(open: RemoteOpen) {
    let n = pending().peek().map_or(1, |(n, _)| n + 1);
    pending().set(Some((n, open)));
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

/// Plays what was asked once the library was read, and hears the desktop's later launches. In the root.
#[kompozable]
pub fn RemoteOpener() {
    // (this launch's own command line, once: the desktop's first launch; a later one comes as a second instance)
    static FIRST: std::sync::Once = std::sync::Once::new();
    FIRST.call_once(|| {
        if let Some(open) = from_args(&std::env::args().collect::<Vec<_>>()) {
            request(open);
        }
    });
    SecondInstanceHandler(on_second_instance = |launch: SecondInstance| {
        if let Some(open) = from_args(&launch.args) {
            request(open);
        }
    });
    let checked = crate::library::status().checked;
    let asked = pending().get().map(|(n, _)| n);
    LaunchedEffect((checked, asked), async move {
        if !checked {
            return;
        }
        let Some((_, open)) = pending().peek() else { return };
        pending().set(None);
        crate::platform::bridge().log(&format!("open: {} songs of another device asked to play", open.paths.len()));
        play(player(), &open);
        crate::ui::shell::drain_notices();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split(' ').map(str::to_string).collect()
    }

    #[test]
    fn a_command_line_gives_the_device_its_paths_and_the_start() {
        let open = from_args(&args("tini --konrul-device p1 --konrul-path /m/a.mp3 --konrul-path /m/b.flac --konrul-index 1"));
        assert_eq!(open, Some(RemoteOpen { device: "p1".into(), paths: vec!["/m/a.mp3".into(), "/m/b.flac".into()], index: 1 }));
    }

    #[test]
    fn a_command_line_without_a_device_or_a_path_asks_nothing() {
        assert_eq!(from_args(&args("tini")), None);
        assert_eq!(from_args(&args("tini --konrul-device p1")), None);
        assert_eq!(from_args(&args("tini --konrul-path /m/a.mp3")), None);
        assert_eq!(from_args(&args("tini --konrul-device p1 --konrul-path")), None);
        assert_eq!(from_args(&args("tini --konrul-device p1 --konrul-path /a --konrul-index x")), None);
    }

    #[test]
    fn an_index_outside_the_list_starts_at_the_first() {
        let open = from_args(&args("tini --konrul-device p1 --konrul-path /m/a.mp3 --konrul-index 5")).unwrap();
        assert_eq!(open.index, 0);
    }

    #[test]
    fn empty_paths_are_left_out() {
        let open = RemoteOpen::new("p1", vec![String::new(), "/m/a.mp3".into()], 0).unwrap();
        assert_eq!(open.paths, vec!["/m/a.mp3".to_string()]);
        assert_eq!(RemoteOpen::new("p1", vec![String::new()], 0), None);
    }

    #[test]
    fn its_tracks_are_named_by_the_path_s_last_part() {
        let open = RemoteOpen::new("p1", vec!["/storage/Music/Song One.flac".into()], 0).unwrap();
        let t = &open.tracks()[0];
        assert_eq!((t.device.as_str(), t.path.as_str(), t.name.as_str()), ("p1", "/storage/Music/Song One.flac", "Song One.flac"));
        assert_eq!(t.to_track().title, "Song One");
    }
}
