//! Downloading a device's tracks: `files.get` into Music/Tını, the bar while it runs, the media scan and the message
//! at the end; a paste from Konrul and the paths its `pasted` event names. A fake bridge answers Konrul from a script the test sets and records what it was asked. Its own
//! process: the tests run one after the other on one UI thread (KompozR's).

#[macro_use]
#[path = "support/json.rs"]
mod json;

use json::At;
use kompoz::named_args;
use kompoz::prelude::{Json, JsonElement as Value, JsonObject};
use kompoz::resources::{
    DensityQualifier, LanguageQualifier, RegionQualifier, ResourceEnvironment, StringResource, ThemeQualifier,
    get_string_in, run_blocking,
};
use kompoz::test::{KompozTestRule, on_the_ui_thread};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use tini::Res;
use tini::konrul::{KonrulState, set_konrul_state};
use tini::platform::{Bridge, Permission, install_bridge};
use tini::remote::{DeviceMusic, set_device_music};
use tini::transfers::{self, Kind};
use tini::ui::shell::{Screen, Tab, pop, push, set_tab};
use tini_konrul::RemoteTrack;
use tini_library::Track;

/// What the fake Konrul does: the `transfers` rows it answers in turn (the last stays), the `events` it gives.
#[derive(Default)]
struct Script {
    rows: Vec<Value>,
    events: Value,
    calls: Vec<Value>,
    scanned: Vec<String>,
    fail_cancel: bool,
    /// How many `events` calls answer nothing before `events` is given (Konrul hadn't queued it yet).
    events_late: u32,
    /// The threads the bridge was called on.
    threads: Vec<String>,
}

/// Records the thread the bridge is called on.
fn called_here() {
    let name = std::thread::current().name().unwrap_or("unnamed").to_string();
    script().lock().unwrap_or_else(|e| e.into_inner()).threads.push(name);
}

fn script() -> &'static Mutex<Script> {
    static S: OnceLock<Mutex<Script>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(Script::default()))
}

const MUSIC: &str = "/storage/emulated/0/Music/Tını";

struct FakeBridge {
    dir: PathBuf,
}

impl Bridge for FakeBridge {
    fn query_audio(&self) -> Vec<Track> {
        vec![Track { id: 1, uri: "content://media/external/audio/media/1".into(), path: "/storage/emulated/0/Music/Song.flac".into(), name: "Song.flac".into(), mime: "audio/flac".into(), title: "Song".into(), artist: Some("Ayla".into()), ..Track::default() }]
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
        self.dir.join("cache")
    }
    fn data_dir(&self) -> PathBuf {
        self.dir.join("data")
    }
    fn music_dir(&self) -> Option<PathBuf> {
        called_here();
        Some(PathBuf::from(MUSIC))
    }
    fn scan_files(&self, paths: &[String]) {
        script().lock().unwrap_or_else(|e| e.into_inner()).scanned.extend(paths.iter().cloned());
    }
    fn konrul_call(&self, line: &str) -> Option<String> {
        let v = Json.try_parse_to_json_element(line).ok()?;
        let id = v.at("id").u64()?;
        called_here();
        let mut s = script().lock().unwrap_or_else(|e| e.into_inner());
        s.calls.push(v.clone());
        let result = match v.at("method").str()? {
            "files.get" => json!({ "transfer_id": "t1" }),
            "paste" => json!({ "count": 1, "paste_id": "x1" }),
            "transfers" => {
                let row = if s.rows.len() > 1 { s.rows.remove(0) } else { s.rows[0].clone() };
                json!([row])
            }
            "events" if s.events_late > 0 => {
                s.events_late -= 1;
                json!([])
            }
            "events" => s.events.clone(),
            "cancel" if s.fail_cancel => return Some(format!(r#"{{"id":{id},"error":{{"code":"device_offline"}}}}"#)),
            "cancel" => json!({}),
            _ => return Some(format!(r#"{{"id":{id},"error":{{"code":"not_shared"}}}}"#)),
        };
        Some(json!({ "id": id, "result": result }).to_string())
    }
}

fn install() {
    static DIR: OnceLock<()> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("tini-transfers-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        install_bridge(Box::leak(Box::new(FakeBridge { dir })));
    });
}

fn row(state: &str, error: &str) -> Value {
    json!({ "id": "t1", "name": "a.flac", "files_done": 0, "files_total": 1, "bytes_done": 10, "bytes_total": 100, "state": state, "error": error })
}

fn set_script(rows: Vec<Value>, events: Value) {
    *script().lock().unwrap_or_else(|e| e.into_inner()) = Script { rows, events, ..Script::default() };
}

fn track(path: &str, title: &str) -> RemoteTrack {
    RemoteTrack {
        device: "p1".into(),
        item: json!(path),
        path: path.into(),
        name: format!("{title}.flac"),
        size: 1,
        title: title.into(),
        artist: "Ayla".into(),
        album: "Deniz".into(),
        track: 1,
        duration_ms: 1000,
        ..Default::default()
    }
}

fn text(r: StringResource) -> String {
    let english = ResourceEnvironment::new(
        LanguageQualifier::new("en"),
        RegionQualifier::new(""),
        ThemeQualifier::select_by_value(false),
        DensityQualifier::Mdpi,
    );
    run_blocking(get_string_in(&english, &r)).unwrap()
}

fn wait_for_text(rule: &KompozTestRule, t: &str) {
    let t2 = t.to_string();
    named_args!(rule.wait_until(
        condition_description = Some(t),
        timeout_millis = 8_000,
        condition = || !rule.on_all_nodes_with_text(&t2).is_empty()
    ));
}

/// Device `p1` with one loaded track, the shell on its page.
fn on_device_page() {
    install();
    let devices = tini_konrul::devices(&json!([{ "id": "p1", "name": "Kasım's PC", "platform": "linux", "online": true }]));
    set_konrul_state(KonrulState::Ready(devices));
    set_device_music("p1", DeviceMusic::new("p1", vec![track("/m/a.flac", "Rüzgar")], 1, true, None));
    while pop() {}
    set_tab(Tab::Devices);
    push(Screen::Device("p1".into()));
}

fn calls(method: &str) -> Vec<Value> {
    script().lock().unwrap_or_else(|e| e.into_inner()).calls.iter().filter(|c| c.at("method").str() == Some(method)).cloned().collect()
}

fn wait_idle(rule: &KompozTestRule) {
    named_args!(rule.wait_until(timeout_millis = 8_000, condition = || transfers::running().is_none()));
}

#[test]
fn download_asks_files_get_into_music_dir() {
    on_the_ui_thread(|| {
        install();
        set_script(vec![row("done", "")], json!([]));
        while pop() {}
        let rule = KompozTestRule::new(tini::App);
        transfers::download("p1", vec!["/m/a.flac".into()]);
        // (its end is waited for, not only the bar's: the scan and the message come after the bar goes, and would
        // land in the next test)
        wait_for_text(&rule, &text(Res::string::downloaded()));
        let get = calls("files.get");
        assert_eq!(get.len(), 1);
        assert_eq!(get[0].at("params"), json!({ "device": "p1", "paths": ["/m/a.flac"], "dest": MUSIC }));
    });
}

#[test]
fn finished_download_scans_and_says_where() {
    on_the_ui_thread(|| {
        install();
        let got = format!("{MUSIC}/a.flac");
        set_script(
            vec![row("running", ""), row("done", "")],
            json!([{ "event": "files.got", "transfer_id": "t1", "device_id": "p1", "paths": [&got] }]),
        );
        while pop() {}
        let rule = KompozTestRule::new(tini::App);
        transfers::download("p1", vec!["/m/a.flac".into()]);
        // (while it runs, its bar shows with its name and a cancel)
        wait_for_text(&rule, &text(Res::string::cancel()));
        assert_eq!(transfers::running().map(|r| r.kind), Some(Kind::Download));
        wait_for_text(&rule, &text(Res::string::downloaded()));
        assert_eq!(script().lock().unwrap_or_else(|e| e.into_inner()).scanned, vec![got]);
        // (the bar is gone before the message shows)
        assert!(transfers::running().is_none());
    });
}

#[test]
fn a_late_files_got_is_waited_for() {
    on_the_ui_thread(|| {
        install();
        let got = format!("{MUSIC}/a.flac");
        set_script(vec![row("done", "")], json!([{ "event": "files.got", "transfer_id": "t1", "device_id": "p1", "paths": [&got] }]));
        script().lock().unwrap_or_else(|e| e.into_inner()).events_late = 2;
        while pop() {}
        let rule = KompozTestRule::new(tini::App);
        transfers::download("p1", vec!["/m/a.flac".into()]);
        wait_for_text(&rule, &text(Res::string::downloaded()));
        assert_eq!(script().lock().unwrap_or_else(|e| e.into_inner()).scanned, vec![got]);
        // (asked again, waiting a while each time)
        let events = calls("events");
        assert_eq!(events.len(), 3);
        assert!(events.iter().all(|e| e.at("params").at("wait_ms").u64().is_some_and(|ms| ms > 0)), "{events:?}");
    });
}

#[test]
fn no_files_got_scans_the_transfers_name_in_music() {
    on_the_ui_thread(|| {
        install();
        // (Konrul never says where the files went: the row's name in Music/Tını is scanned)
        set_script(vec![row("done", "")], json!([]));
        while pop() {}
        let rule = KompozTestRule::new(tini::App);
        transfers::download("p1", vec!["/m/a.flac".into()]);
        wait_for_text(&rule, &text(Res::string::downloaded()));
        assert_eq!(script().lock().unwrap_or_else(|e| e.into_inner()).scanned, vec![format!("{MUSIC}/a.flac")]);
        assert!(rule.on_all_nodes_with_text(&text(Res::string::saved_in_konrul())).is_empty());
    });
}

/// `row` as Konrul gives it for a download: no name (it names only the file it sends).
fn unnamed(state: &str) -> Value {
    let r = row(state, "");
    r.json_object().iter().map(|(k, v)| (k, if k == "name" { json!("") } else { v.clone() })).collect::<JsonObject>().into()
}

#[test]
fn download_bar_names_the_file_konrul_leaves_unnamed() {
    on_the_ui_thread(|| {
        install();
        set_script(vec![unnamed("running")], json!([]));
        while pop() {}
        let rule = KompozTestRule::new(tini::App);
        transfers::download("p1", vec!["/m/Sinfonia #20.flac".into()]);
        wait_for_text(&rule, &text(Res::string::downloading()).replace("%1$s", "Sinfonia #20.flac"));
        transfers::cancel();
        named_args!(rule.wait_until(timeout_millis = 8_000, condition = || !calls("cancel").is_empty()));
        script().lock().unwrap_or_else(|e| e.into_inner()).rows = vec![unnamed("cancelled")];
        // (ended before the next test starts one)
        named_args!(rule.wait_until(timeout_millis = 8_000, condition = || transfers::running().is_none()));
    });
}

#[test]
fn no_files_got_scans_the_asked_files_name_when_unnamed() {
    on_the_ui_thread(|| {
        install();
        set_script(vec![unnamed("done")], json!([]));
        while pop() {}
        let rule = KompozTestRule::new(tini::App);
        transfers::download("p1", vec!["/m/Sinfonia #20.flac".into()]);
        wait_for_text(&rule, &text(Res::string::downloaded()));
        assert_eq!(script().lock().unwrap_or_else(|e| e.into_inner()).scanned, vec![format!("{MUSIC}/Sinfonia #20.flac")]);
    });
}

#[test]
fn konrul_is_asked_on_kompoz_workers() {
    on_the_ui_thread(|| {
        install();
        set_script(vec![row("running", "")], json!([]));
        while pop() {}
        let rule = KompozTestRule::new(tini::App);
        transfers::download("p1", vec!["/m/a.flac".into()]);
        wait_for_text(&rule, &text(Res::string::cancel()));
        transfers::cancel();
        named_args!(rule.wait_until(timeout_millis = 8_000, condition = || !calls("cancel").is_empty()));
        script().lock().unwrap_or_else(|e| e.into_inner()).rows = vec![row("cancelled", "")];
        wait_idle(&rule);
        // (KompozR's workers live as long as the app, attached to the JVM once; a short-lived thread would end
        // attached, and ART aborts)
        let threads = script().lock().unwrap_or_else(|e| e.into_inner()).threads.clone();
        assert!(threads.len() >= 3, "{threads:?}");
        assert!(threads.iter().all(|t| t.starts_with("kompoz-background")), "{threads:?}");
    });
}

#[test]
fn download_outside_music_dir_says_konrul_folder() {
    on_the_ui_thread(|| {
        install();
        set_script(
            vec![row("done", "")],
            json!([{ "event": "files.got", "transfer_id": "t1", "device_id": "p1", "paths": ["/data/konrul/Downloads/a.flac"] }]),
        );
        while pop() {}
        let rule = KompozTestRule::new(tini::App);
        transfers::download("p1", vec!["/m/a.flac".into()]);
        wait_for_text(&rule, &text(Res::string::saved_in_konrul()));
        assert_eq!(script().lock().unwrap_or_else(|e| e.into_inner()).scanned, vec!["/data/konrul/Downloads/a.flac".to_string()]);
    });
}

#[test]
fn failed_transfer_says_why() {
    on_the_ui_thread(|| {
        install();
        set_script(vec![row("failed", "disk full")], json!([]));
        while pop() {}
        let rule = KompozTestRule::new(tini::App);
        transfers::download("p1", vec!["/m/a.flac".into()]);
        wait_for_text(&rule, "Couldn't finish: disk full");
        assert!(script().lock().unwrap_or_else(|e| e.into_inner()).scanned.is_empty());
    });
}

#[test]
fn a_vanished_transfer_ends_the_bar() {
    on_the_ui_thread(|| {
        install();
        // (the rows never have transfer t1: Konrul restarted)
        set_script(vec![json!({ "id": "other", "state": "running" })], json!([]));
        while pop() {}
        let rule = KompozTestRule::new(tini::App);
        transfers::download("p1", vec!["/m/a.flac".into()]);
        wait_for_text(&rule, &text(Res::string::transfer_failed_unknown()));
        assert!(transfers::running().is_none());
    });
}

#[test]
fn cancel_clears_the_bar_when_konrul_cannot_be_asked() {
    on_the_ui_thread(|| {
        install();
        set_script(vec![row("running", "")], json!([]));
        script().lock().unwrap_or_else(|e| e.into_inner()).fail_cancel = true;
        while pop() {}
        let rule = KompozTestRule::new(tini::App);
        transfers::download("p1", vec!["/m/a.flac".into()]);
        wait_for_text(&rule, &text(Res::string::cancel()));
        transfers::cancel();
        wait_idle(&rule);
    });
}

#[test]
fn only_one_transfer_at_a_time() {
    on_the_ui_thread(|| {
        install();
        set_script(vec![row("running", "")], json!([]));
        while pop() {}
        let rule = KompozTestRule::new(tini::App);
        transfers::download("p1", vec!["/m/a.flac".into()]);
        transfers::download("p1", vec!["/m/b.flac".into()]);
        wait_for_text(&rule, &text(Res::string::cancel()));
        assert_eq!(calls("files.get").len(), 1);
        // (cancel is asked of Konrul by the id it gave)
        transfers::cancel();
        named_args!(rule.wait_until(timeout_millis = 8_000, condition = || !calls("cancel").is_empty()));
        assert_eq!(calls("cancel")[0].at("params"), json!({ "transfer_id": "t1" }));
        // (a cancelled one says nothing and ends)
        script().lock().unwrap_or_else(|e| e.into_inner()).rows = vec![row("cancelled", "")];
        wait_idle(&rule);
    });
}

#[test]
fn remote_menu_offers_download() {
    on_the_ui_thread(|| {
        on_device_page();
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, &text(Res::string::tab_tracks()));
        rule.on_node_with_text(&text(Res::string::tab_tracks())).perform_click();
        wait_for_text(&rule, "Rüzgar");
        rule.on_node_with_text("Rüzgar").perform_touch_input(|t| named_args!(t.long_click()));
        wait_for_text(&rule, &text(Res::string::download_here()));
        rule.on_node_with_text(&text(Res::string::add_to_queue())).assert_exists();
    });
}

#[test]
fn local_menu_has_no_download() {
    on_the_ui_thread(|| {
        install();
        while pop() {}
        set_tab(Tab::Tracks);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Song");
        rule.on_node_with_text("Song").perform_touch_input(|t| named_args!(t.long_click()));
        wait_for_text(&rule, &text(Res::string::add_to_queue()));
        assert!(rule.on_all_nodes_with_text(&text(Res::string::download_here())).is_empty());
    });
}

#[test]
fn a_paste_gives_the_paths_its_pasted_event_names() {
    on_the_ui_thread(|| {
        install();
        set_script(
            vec![row("running", "")],
            json!([
                { "event": "pasted", "paste_id": "other", "dir": "/m", "paths": ["/m/b.flac"] },
                { "event": "pasted", "paste_id": "x1", "dir": "/m", "paths": ["/m/a (2).flac"] }
            ]),
        );
        while pop() {}
        assert_eq!(tini::paste::paste_and_wait("/m"), Ok(vec!["/m/a (2).flac".to_string()]));
        let asked = calls("paste");
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].at("params").at("dir").str(), Some("/m"));
        let types = asked[0].at("params").at("types");
        let first = tini_konrul::json::array(Some(&types)).and_then(|a| a.iter().next()).and_then(|t| t.str());
        assert_eq!(first, Some("audio/"));
    });
}

#[test]
fn a_paste_that_never_says_gives_no_paths() {
    on_the_ui_thread(|| {
        install();
        set_script(vec![row("running", "")], json!([]));
        while pop() {}
        assert_eq!(tini::paste::paste_and_wait("/m"), Ok(Vec::new()));
    });
}
