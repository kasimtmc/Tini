//! The app reaching Konrul: one request line through the bridge, its answer read, the devices as a state.
//! Its own process: the installed bridge is the test's.

use kompoz::prelude::{Json, JsonObject};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tini::konrul::{KonrulState, call, read_devices};
use tini::platform::{Bridge, Permission, install_bridge};
use tini_konrul::Reason;

/// A platform whose Konrul answers from a closure (`None`: Konrul isn't there); it keeps the lines it was asked.
struct Fake {
    answer: Box<dyn Fn(&str) -> Option<String> + Send + Sync>,
    lines: Mutex<Vec<String>>,
}

impl Bridge for Fake {
    fn query_audio(&self) -> Vec<tini_library::Track> {
        Vec::new()
    }
    fn permission(&self) -> Permission {
        Permission::None
    }
    fn request_permission(&self) {}
    fn open_app_settings(&self) {}
    fn cover(&self, _: i64, _: &str, _: u32, _: &Path) -> bool {
        false
    }
    fn cache_dir(&self) -> PathBuf {
        std::env::temp_dir()
    }
    fn data_dir(&self) -> PathBuf {
        std::env::temp_dir()
    }
    fn konrul_call(&self, line: &str) -> Option<String> {
        self.lines.lock().unwrap().push(line.to_string());
        (self.answer)(line)
    }
}

/// The tests share one process and one bridge: they run one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn install(answer: impl Fn(&str) -> Option<String> + Send + Sync + 'static) -> &'static Fake {
    let fake: &'static Fake = Box::leak(Box::new(Fake { answer: Box::new(answer), lines: Mutex::new(Vec::new()) }));
    install_bridge(fake);
    fake
}

fn id_of(line: &str) -> u64 {
    tini_konrul::json::unsigned(Json.parse_to_json_element(line).get("id")).unwrap()
}

#[test]
fn call_sends_one_line_and_reads_result() {
    let _g = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let fake = install(|line| Some(format!(r#"{{"id":{},"result":[{{"id":"a"}}]}}"#, id_of(line))));
    let got = call("devices", JsonObject::default()).unwrap();
    assert_eq!(got, Json.parse_to_json_element(r#"[{"id": "a"}]"#));
    let lines = fake.lines.lock().unwrap();
    assert_eq!(lines.len(), 1);
    assert!(!lines[0].contains('\n'));
    let sent = Json.parse_to_json_element(&lines[0]);
    assert_eq!(tini_konrul::json::string(sent.get("method")), Some("devices"));
}

#[test]
fn no_konrul_is_not_running() {
    let _g = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    install(|_| None);
    assert_eq!(call("devices", JsonObject::default()), Err("not_running".to_string()));
    assert_eq!(read_devices(), KonrulState::Missing(Reason::NotInstalled));
}

#[test]
fn devices_read() {
    let _g = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    install(|line| {
        Some(format!(
            r#"{{"id":{},"result":[{{"id":"d1","name":"Desk","platform":"linux","online":true,"takes_fling":false}},{{"id":"d2","name":"Laptop","platform":"windows","online":false,"takes_fling":false}}]}}"#,
            id_of(line)
        ))
    });
    let KonrulState::Ready(list) = read_devices() else { panic!("not ready") };
    assert_eq!(list.len(), 2);
    assert_eq!((list[0].name.as_str(), list[0].online), ("Desk", true));
    assert_eq!((list[1].name.as_str(), list[1].online), ("Laptop", false));
}

#[test]
fn the_state_is_set_from_any_thread() {
    let _g = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(tini::konrul::konrul_state(), KonrulState::Unknown);
    std::thread::spawn(|| tini::konrul::set_konrul_state(KonrulState::Missing(Reason::Offline))).join().unwrap();
    assert_eq!(tini::konrul::konrul_state(), KonrulState::Missing(Reason::Offline));
}
