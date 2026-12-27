//! A fake Konrul with the app-message relay (`features` holding "apps.relay"): a bridge whose `konrul_call` answers
//! `status`, `apps.send`, `apps.has` and `events` for in-process "devices", as Konrul's contract says. The process is one Tını at a time: `as_device` says which
//! device it is now; what one device sends is queued as an `apps.message` event for the other, given by `events`
//! when the fake is that device. Every request is recorded. Its including test declares `support/json.rs` first.

use crate::json::At;
use kompoz::prelude::{Json, JsonArray, JsonElement};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};
use tini::platform::{Bridge, Permission, install_bridge};
use tini_library::Track;

/// A device the fake knows.
#[derive(Default)]
pub struct Device {
    pub paired: bool,
    pub online: bool,
    /// Tını is installed there.
    pub tini: bool,
    /// Tını runs there (else a send without `open` is refused `not_running`).
    pub running: bool,
    /// Its events not asked for yet.
    pub queue: VecDeque<JsonElement>,
}

/// What the fake is now.
#[derive(Default)]
pub struct World {
    /// The device this process is.
    pub me: String,
    /// Whether `status` reports the relay (`features` holding "apps.relay").
    pub relay: bool,
    pub devices: HashMap<String, Device>,
    /// An error code every `apps.send` answers (Konrul's own refusals).
    pub send_error: Option<String>,
    /// Every request line, as sent.
    pub calls: Vec<JsonElement>,
    /// How long `events` takes to answer (its queue read at the end).
    pub events_delay: Option<std::time::Duration>,
    /// The bridge's absolute paths of its audio, by id (Android's MediaStore DATA).
    pub audio_paths: Vec<(i64, String)>,
    /// The questions the bridge was asked to put to the user by a notification: id, device, question, allow, refuse.
    pub asks: Vec<(u64, String, String, String, String)>,
    /// The questions whose notification was taken away.
    pub unasks: Vec<u64>,
    /// What the bridge was told of playing for a controller (`Bridge::serve`), in order.
    pub serving: Vec<bool>,
    /// Konrul isn't there (closed, restarting): every request fails as an unreachable socket does.
    pub down: bool,
}

/// The largest body the fake relays (Konrul's cap).
pub const MAX_BODY: usize = 64 * 1024;

pub struct FakeRelay {
    world: Mutex<World>,
    dir: PathBuf,
}

impl FakeRelay {
    pub fn world(&self) -> MutexGuard<'_, World> {
        self.world.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A fresh world: devices `a` and `b`, paired, online, both with Tını running; this process is `a`; the relay on.
    pub fn reset(&self) {
        let mut w = self.world();
        *w = World { me: "a".into(), relay: true, ..World::default() };
        for id in ["a", "b"] {
            w.devices.insert(id.into(), Device { paired: true, online: true, tini: true, running: true, queue: VecDeque::new() });
        }
    }

    /// This process is device `id` from now on.
    pub fn as_device(&self, id: &str) {
        self.world().me = id.to_string();
    }

    /// Queues `event` for device `id`.
    pub fn queue(&self, id: &str, event: JsonElement) {
        self.world().devices.entry(id.to_string()).or_default().queue.push_back(event);
    }

    /// The requests of `method` so far.
    pub fn calls(&self, method: &str) -> Vec<JsonElement> {
        self.world().calls.iter().filter(|c| c.at("method").str() == Some(method)).cloned().collect()
    }

    fn answer(&self, request: &JsonElement) -> Result<JsonElement, String> {
        let mut w = self.world();
        w.calls.push(request.clone());
        if let Some(delay) = w.events_delay.filter(|_| request.at("method").str() == Some("events")) {
            // (the world free meanwhile)
            drop(w);
            std::thread::sleep(delay);
            w = self.world();
        }
        let p = &request.at("params");
        match request.at("method").str().unwrap_or_default() {
            "status" => {
                let features: Vec<&str> = if w.relay { vec!["files.stream", "apps.relay"] } else { vec!["files.stream"] };
                Ok(json!({ "api_version": 6, "ready": true, "device_id": w.me.as_str(), "features": features.into_iter().collect::<JsonArray>() }))
            }
            "apps.send" | "apps.has" if !w.relay => Err("unknown_method".into()),
            "apps.send" => {
                if let Some(code) = w.send_error.clone() {
                    return Err(code);
                }
                let to = p.at("device").str().unwrap_or_default().to_string();
                let body = p.at("body");
                if body.to_string().len() > MAX_BODY {
                    return Err("too_big".into());
                }
                let me = w.me.clone();
                let d = w.devices.get_mut(&to).filter(|d| d.paired).ok_or("not_paired")?;
                if !d.online {
                    return Err("device_offline".into());
                }
                if !d.tini || p.at("app").str() != Some("tini") {
                    return Err("app_missing".into());
                }
                if !d.running && tini_konrul::json::flag(p.get("open")) != Some(true) {
                    return Err("not_running".into());
                }
                d.queue.push_back(json!({ "event": "apps.message", "device": me, "app": "tini", "body": body }));
                Ok(json!({}))
            }
            "apps.has" => {
                let to = p.at("device").str().unwrap_or_default().to_string();
                let d = w.devices.get(&to).filter(|d| d.paired).ok_or("not_paired")?;
                if !d.online {
                    return Err("device_offline".into());
                }
                let installed = d.tini && p.at("app").str() == Some("tini");
                Ok(json!({ "installed": installed, "running": installed && d.running }))
            }
            "events" => {
                let me = w.me.clone();
                let q = &mut w.devices.entry(me).or_default().queue;
                Ok(q.drain(..).collect::<JsonArray>().into())
            }
            _ => Err("unknown_method".into()),
        }
    }
}

struct FakeBridge(&'static FakeRelay);

impl Bridge for FakeBridge {
    fn query_audio(&self) -> Vec<Track> {
        Vec::new()
    }
    fn permission(&self) -> Permission {
        Permission::Granted
    }
    fn request_permission(&self) {}
    fn open_app_settings(&self) {}
    fn cover(&self, _: i64, _: &str, _: u32, _: &Path) -> bool {
        false
    }
    fn cache_dir(&self) -> PathBuf {
        self.0.dir.join("cache")
    }
    fn data_dir(&self) -> PathBuf {
        self.0.dir.join("data")
    }
    fn audio_paths(&self) -> Vec<(i64, String)> {
        self.0.world().audio_paths.clone()
    }
    fn ask(&self, id: u64, device: &str, question: &str, allow: &str, refuse: &str) {
        self.0.world().asks.push((id, device.into(), question.into(), allow.into(), refuse.into()));
    }
    fn unask(&self, id: u64) {
        self.0.world().unasks.push(id);
    }
    fn serve(&self, on: bool) {
        self.0.world().serving.push(on);
    }
    fn konrul_call(&self, line: &str) -> Option<String> {
        let request = Json.try_parse_to_json_element(line).ok()?;
        if self.0.world().down {
            self.0.world().calls.push(request);
            return None;
        }
        let id = request.at("id");
        Some(match self.0.answer(&request) {
            Ok(result) => json!({ "id": id, "result": result }),
            Err(code) => json!({ "id": id, "error": { "code": code } }),
        }
        .to_string())
    }
}

/// The fake, installed as the process's bridge (once), reset.
pub fn install() -> &'static FakeRelay {
    static FAKE: OnceLock<&'static FakeRelay> = OnceLock::new();
    let fake = *FAKE.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("tini-relay-test-{}", std::process::id()));
        let fake: &'static FakeRelay = Box::leak(Box::new(FakeRelay { world: Mutex::new(World::default()), dir }));
        install_bridge(Box::leak(Box::new(FakeBridge(fake))));
        fake
    });
    fake.reset();
    fake
}
