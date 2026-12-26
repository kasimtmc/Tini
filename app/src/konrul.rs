//! The app's way to Konrul: one request line through the bridge, its answer read, and what the UI shows of it (the
//! devices, or why there are none). Every call blocks (up to 25 s on Android): run it on a worker, never on the UI
//! thread.

use crate::platform::bridge;
use kompoz::prelude::*;
use serde_json::Value;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use tini_konrul::{Device, Reason, answer, devices, reason, request_line};

/// Calls Konrul's `method`: its result, or its error code (`not_running` when there is no Konrul to ask).
pub fn call(method: &str, params: Value) -> Result<Value, String> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let line = request_line(NEXT.fetch_add(1, Ordering::Relaxed), method, params);
    let back = bridge().konrul_call(&line).ok_or_else(|| "not_running".to_string())?;
    answer(&back)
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
    match call("devices", Value::Object(Default::default())) {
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
    });
}
