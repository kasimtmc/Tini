//! A fake Konrul with the app-message relay (API 6): a bridge whose `konrul_call` answers `status`, `apps.send`,
//! `apps.has` and `events` for in-process "devices". The process is one Tını at a time: `as_device` says which
//! device it is now; what one device sends is queued as an `apps.message` event for the other, given by `events`
//! when the fake is that device. Every request is recorded.

use serde_json::{Value, json};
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
    /// Its events not asked for yet.
    pub queue: VecDeque<Value>,
}

/// What the fake is now.
#[derive(Default)]
pub struct World {
    /// The device this process is.
    pub me: String,
    /// The API version `status` reports.
    pub api: u64,
    pub devices: HashMap<String, Device>,
    /// An error code every `apps.send` answers (Konrul's own refusals).
    pub send_error: Option<String>,
    /// Every request line, as sent.
    pub calls: Vec<Value>,
    /// How long `events` takes to answer (its queue read at the end).
    pub events_delay: Option<std::time::Duration>,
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

    /// A fresh world: devices `a` and `b`, paired, online, both with Tını; this process is `a`; API 6.
    pub fn reset(&self) {
        let mut w = self.world();
        *w = World { me: "a".into(), api: 6, ..World::default() };
        for id in ["a", "b"] {
            w.devices.insert(id.into(), Device { paired: true, online: true, tini: true, queue: VecDeque::new() });
        }
    }

    /// This process is device `id` from now on.
    pub fn as_device(&self, id: &str) {
        self.world().me = id.to_string();
    }

    /// Queues `event` for device `id`.
    pub fn queue(&self, id: &str, event: Value) {
        self.world().devices.entry(id.to_string()).or_default().queue.push_back(event);
    }

    /// The requests of `method` so far.
    pub fn calls(&self, method: &str) -> Vec<Value> {
        self.world().calls.iter().filter(|c| c["method"] == method).cloned().collect()
    }

    fn answer(&self, request: &Value) -> Result<Value, String> {
        let mut w = self.world();
        w.calls.push(request.clone());
        if let Some(delay) = w.events_delay.filter(|_| request["method"] == "events") {
            // (the world free meanwhile)
            drop(w);
            std::thread::sleep(delay);
            w = self.world();
        }
        let p = &request["params"];
        match request["method"].as_str().unwrap_or_default() {
            "status" => Ok(json!({ "api_version": w.api, "ready": true, "device_id": w.me })),
            _ if w.api < 6 => Err("unknown_method".into()),
            "apps.send" => {
                if let Some(code) = w.send_error.clone() {
                    return Err(code);
                }
                let to = p["device"].as_str().unwrap_or_default().to_string();
                let body = p["body"].clone();
                if body.to_string().len() > MAX_BODY {
                    return Err("too_big".into());
                }
                let me = w.me.clone();
                let d = w.devices.get_mut(&to).filter(|d| d.paired).ok_or("not_paired")?;
                if !d.online {
                    return Err("device_offline".into());
                }
                if !d.tini || p["app"] != "tini" {
                    return Err("app_missing".into());
                }
                d.queue.push_back(json!({ "event": "apps.message", "device": me, "body": body }));
                Ok(json!({}))
            }
            "apps.has" => {
                let to = p["device"].as_str().unwrap_or_default();
                Ok(json!(w.devices.get(to).is_some_and(|d| d.paired && d.online && d.tini) && p["app"] == "tini"))
            }
            "events" => {
                let me = w.me.clone();
                let q = &mut w.devices.entry(me).or_default().queue;
                Ok(Value::Array(q.drain(..).collect()))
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
    fn konrul_call(&self, line: &str) -> Option<String> {
        let request: Value = serde_json::from_str(line).ok()?;
        let id = request["id"].clone();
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
