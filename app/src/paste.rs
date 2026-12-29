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

/// Pastes Konrul's audio files into folder `dir` (absolute), on one of KompozR's workers; a refusal is said with
/// Konrul's code.
pub fn paste_into(dir: String) {
    kompoz::coroutines::run_in_background(move || {
        let params = build_json_object(|o| {
            o.put("dir", dir.as_str());
            o.put("types", types());
        });
        match call("paste", params) {
            Ok(_) => crate::platform::bridge().log("paste: done"),
            Err(code) => {
                crate::platform::bridge().log(&format!("paste: refused ({code})"));
                notify(Message::TransferFailed(code));
            }
        }
        refresh();
    });
}
