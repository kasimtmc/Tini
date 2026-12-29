//! Pasting from Konrul (the desktop's): what Konrul holds to paste (files copied or cut in its Files on another
//! device, or the ones last received here), only the audio among them, put in a folder of the library through its
//! `clip` and `paste`. Only where Konrul's `status` names the `paste` feature; Android has none. Konrul tells the
//! user itself as it is done; Tını's folder watch sees the new tracks.

use crate::konrul::call;
use crate::ui::shell::{Message, notify};
use kompoz::prelude::*;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use tini_konrul::json::{array, string, unsigned};

/// The feature in Konrul's `status` that says it pastes.
const FEATURE: &str = "paste";
/// What is pasted: the audio files only (a MIME type's start, as Konrul takes it).
const AUDIO: &str = "audio/";

/// How many audio files Konrul has to paste (none: nothing, or no Konrul that pastes); a state the menus follow.
fn state() -> &'static MutableState<Option<u64>> {
    static STATE: OnceLock<MutableState<Option<u64>>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(None))
}

/// How many audio files there are to paste, as last asked ([`refresh`]); none: nothing to paste.
pub fn available() -> Option<u64> {
    if cfg!(target_os = "android") { None } else { state().get() }
}

fn types() -> JsonArray {
    build_json_array(|a| {
        a.add(AUDIO);
    })
}

/// Asks Konrul again what it has to paste, on one of KompozR's workers (one ask at a time); the menus show it as it
/// comes.
pub fn refresh() {
    if cfg!(target_os = "android") {
        return;
    }
    static ASKING: AtomicBool = AtomicBool::new(false);
    if ASKING.swap(true, Ordering::AcqRel) {
        return;
    }
    kompoz::coroutines::run_in_background(|| {
        let count = ask();
        if state().peek() != count {
            state().set(count);
        }
        ASKING.store(false, Ordering::Release);
    });
}

/// Konrul's `clip` of the audio: how many, if it pastes and has any (blocking).
fn ask() -> Option<u64> {
    let status = call("status", JsonObject::default()).ok()?;
    let pastes = array(status.get("features")).is_some_and(|f| f.iter().any(|x| string(Some(x)) == Some(FEATURE)));
    if !pastes {
        return None;
    }
    let clip = call("clip", build_json_object(|o| {
        o.put("types", types());
    }))
    .ok()?;
    let source = string(clip.get("source")).unwrap_or("");
    let count = unsigned(clip.get("count")).unwrap_or(0);
    (!source.is_empty() && count > 0).then_some(count)
}

/// How long a paste's `pasted` event is waited for (a big file from another device takes a while; a failed one never
/// says), and in how many `events` asks at most.
const PASTED_WAIT: std::time::Duration = std::time::Duration::from_secs(600);
const PASTED_ASKS: u32 = 200;

/// Asks Konrul to paste its audio files into folder `dir` (absolute): the paste's id, or Konrul's code (blocking).
fn start(dir: &str) -> Result<String, String> {
    let params = build_json_object(|o| {
        o.put("dir", dir);
        o.put("types", types());
    });
    let answer = call("paste", params)?;
    Ok(string(answer.get("paste_id")).unwrap_or("").to_string())
}

/// Pastes Konrul's audio files into folder `dir` (absolute) and waits for its `pasted` event: the files' paths as
/// they were saved (a name Konrul gave where one was there already), none if it never said; or Konrul's code.
/// Blocking: on a worker.
pub fn paste_and_wait(dir: &str) -> Result<Vec<String>, String> {
    let id = start(dir)?;
    if id.is_empty() {
        return Ok(Vec::new());
    }
    let wanted = |e: &JsonElement| string(e.get("event")) == Some("pasted") && string(e.get("paste_id")) == Some(id.as_str());
    let Some(event) = crate::konrul::take_event(wanted, PASTED_WAIT, PASTED_ASKS) else {
        crate::platform::bridge().log("paste: no pasted event");
        return Ok(Vec::new());
    };
    let paths = array(event.get("paths")).map(|a| a.iter().filter_map(|p| string(Some(p)).map(str::to_string)).collect());
    Ok(paths.unwrap_or_default())
}

/// Pastes Konrul's audio files into folder `dir` (absolute), on one of KompozR's workers; a refusal is said with
/// Konrul's code.
pub fn paste_into(dir: String) {
    kompoz::coroutines::run_in_background(move || {
        match start(&dir) {
            Ok(_) => crate::platform::bridge().log("paste: done"),
            Err(code) => refused(code),
        }
        refresh();
    });
}

/// Pastes Konrul's audio files into Music/Tını (where downloads go) and adds them at the end of playlist `list`, on
/// one of KompozR's workers: scanned into the library, then written in the list as the paths they were saved at.
pub fn paste_into_playlist(list: String) {
    kompoz::coroutines::run_in_background(move || {
        let bridge = crate::platform::bridge();
        let Some(dir) = bridge.music_dir() else { return refused(String::new()) };
        let _ = std::fs::create_dir_all(&dir);
        match paste_and_wait(&dir.to_string_lossy()) {
            Ok(paths) if paths.is_empty() => {}
            Ok(paths) => {
                bridge.log(&format!("paste: {} into a playlist", paths.len()));
                bridge.scan_files(&paths);
                match crate::playlists::add_paths(&list, &paths) {
                    Ok(()) => {
                        if let Some(l) = crate::playlists::get(&list) {
                            notify(Message::AddedTo(l.name));
                        }
                    }
                    Err(r) => crate::playlists::tell(r),
                }
            }
            Err(code) => refused(code),
        }
        refresh();
    });
}

fn refused(code: String) {
    crate::platform::bridge().log(&format!("paste: refused ({code})"));
    notify(Message::TransferFailed(code));
}
