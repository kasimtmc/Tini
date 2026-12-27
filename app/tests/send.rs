//! Sending local tracks to a device through Konrul's SEND_TO_DEVICE: straight to the one online device, the picker for
//! several, Konrul's own choice for none; the button's being hidden; the transfer that comes back being followed. A
//! fake bridge records what it was asked to send and answers Konrul from a script. Its own process: the tests run one
//! after the other on one UI thread (KompozR's).

#[macro_use]
#[path = "support/json.rs"]
mod json;

use json::At;
use kompoz::named_args;
use kompoz::prelude::{Json, JsonArray, JsonElement as Value};
use kompoz::resources::{
    DensityQualifier, LanguageQualifier, RegionQualifier, ResourceEnvironment, StringResource, ThemeQualifier,
    get_string_in, run_blocking,
};
use kompoz::test::{KompozTestRule, on_the_ui_thread};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use tini::Res;
use tini::konrul::{KonrulState, set_konrul_state};
use tini::platform::{Bridge, Permission, install_bridge};
use tini::player::{Player, install_player, player};
use tini::transfers::{self, Kind};
use tini::ui::shell::{Screen, Tab, pop, push, set_tab};
use tini_konrul::Reason;
use tini_library::{Library, Track};

#[derive(Default)]
struct Script {
    rows: Vec<Value>,
    sends: Vec<(Vec<String>, Option<String>)>,
}

fn script() -> &'static Mutex<Script> {
    static S: OnceLock<Mutex<Script>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(Script::default()))
}

struct FakeBridge {
    dir: PathBuf,
}

impl Bridge for FakeBridge {
    fn query_audio(&self) -> Vec<Track> {
        tracks()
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
    fn send_to_device(&self, uris: &[String], device: Option<&str>) {
        script().lock().unwrap().sends.push((uris.to_vec(), device.map(String::from)));
    }
    fn konrul_call(&self, line: &str) -> Option<String> {
        let v = Json.try_parse_to_json_element(line).ok()?;
        let id = v.at("id").u64()?;
        let mut s = script().lock().unwrap();
        let result = match v.at("method").str()? {
            "devices" => match DEVICES.lock().unwrap().clone() {
                Some(d) => d,
                None => return None,
            },
            "transfers" if !s.rows.is_empty() => {
                let row = if s.rows.len() > 1 { s.rows.remove(0) } else { s.rows[0].clone() };
                json!([row])
            }
            "transfers" => json!([]),
            _ => return Some(format!(r#"{{"id":{id},"error":{{"code":"not_shared"}}}}"#)),
        };
        Some(json!({ "id": id, "result": result }).to_string())
    }
}

/// What the fake Konrul's `devices` answers (`None`: no Konrul).
static DEVICES: Mutex<Option<Value>> = Mutex::new(None);

fn tracks() -> Vec<Track> {
    (1..=2)
        .map(|id| Track {
            id,
            uri: uri(id),
            path: format!("/storage/emulated/0/Music/{id}.flac"),
            name: format!("{id}.flac"),
            mime: "audio/flac".into(),
            title: format!("Song {id}"),
            artist: Some("Ayla".into()),
            album: Some("First Light".into()),
            album_id: 101,
            track: id as u32,
            duration_ms: 180_000,
            ..Track::default()
        })
        .collect()
}

fn uri(id: i64) -> String {
    format!("content://media/external/audio/media/{id}")
}

fn device(id: &str, name: &str, online: bool) -> Value {
    json!({ "id": id, "name": name, "platform": "linux", "online": online, "takes_fling": true })
}

/// Konrul's devices as the app knows them and as the fake answers them; a fresh player on the library, playing 1.
fn setup(devices: Vec<Value>) {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    let dir = DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("tini-send-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        install_bridge(Box::leak(Box::new(FakeBridge { dir: dir.clone() })));
        dir
    });
    *script().lock().unwrap() = Script::default();
    let devices: Value = devices.into_iter().collect::<JsonArray>().into();
    *DEVICES.lock().unwrap() = Some(devices.clone());
    set_konrul_state(KonrulState::Ready(tini_konrul::devices(&devices)));
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let root = dir.join(format!("player-{}", N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let fake = Fake;
    let p = Player::with_backend(Box::new(fake), root.join("data"), root.join("cache"));
    p.library_reloaded(Arc::new(Library::new(tracks())));
    p.play_list(vec![1, 2], 0);
    install_player(p);
    tini::library::skip_restore();
    while pop() {}
    set_tab(Tab::Artists);
}

struct Fake;

impl tini::player::Backend for Fake {
    fn open(&self, _: &str) {}
    fn play(&self) {}
    fn pause(&self) {}
    fn seek(&self, _: u64) {}
    fn state(&self) -> tini::player::BackendState {
        tini::player::BackendState::Playing
    }
    fn position_ms(&self) -> u64 {
        0
    }
    fn duration_ms(&self) -> u64 {
        180_000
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

fn wait_for(rule: &KompozTestRule, what: &str, condition: impl Fn() -> bool) {
    named_args!(rule.wait_until(condition_description = Some(what), timeout_millis = 8_000, condition = condition));
}

fn wait_for_text(rule: &KompozTestRule, t: &str) {
    wait_for(rule, t, || !rule.on_all_nodes_with_text(t).is_empty());
}

fn sends() -> Vec<(Vec<String>, Option<String>)> {
    script().lock().unwrap().sends.clone()
}

fn row(state: &str, error: &str) -> Value {
    json!({ "id": "t1", "device_id": "d1", "name": "1.flac", "files_done": 0, "files_total": 1, "bytes_done": 1, "bytes_total": 10, "state": state, "error": error })
}

/// The app, its library read, on Now playing.
fn now_playing() -> KompozTestRule {
    let rule = KompozTestRule::new(tini::App);
    wait_for_text(&rule, "Ayla");
    push(Screen::NowPlaying);
    rule.wait_for_idle();
    rule
}

fn wait_idle(rule: &KompozTestRule) {
    wait_for(rule, "no transfer", || transfers::running().is_none());
}

#[test]
fn send_goes_straight_to_the_one_online_device() {
    on_the_ui_thread(|| {
        setup(vec![device("p1", "Laptop", true), device("p2", "Old PC", false)]);
        let rule = KompozTestRule::new(tini::App);
        tini::ui::send::send(vec![1, 2]);
        rule.wait_for_idle();
        assert_eq!(sends(), vec![(vec![uri(1), uri(2)], Some("p1".to_string()))]);
        assert!(!tini::ui::send::picking());
    });
}

#[test]
fn send_with_two_online_opens_the_picker() {
    on_the_ui_thread(|| {
        setup(vec![device("p1", "Laptop", true), device("p2", "Desktop", true), device("p3", "Old PC", false)]);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Ayla");
        tini::ui::send::send(vec![1]);
        wait_for_text(&rule, "Desktop");
        assert!(sends().is_empty());
        // (only the online devices)
        rule.on_node_with_text("Old PC").assert_does_not_exist();
        rule.on_node_with_text("Desktop").perform_click();
        rule.wait_for_idle();
        assert_eq!(sends(), vec![(vec![uri(1)], Some("p2".to_string()))]);
        assert!(rule.on_all_nodes_with_text("Desktop").is_empty());
    });
}

#[test]
fn send_with_none_online_uses_konruls_choice() {
    on_the_ui_thread(|| {
        setup(vec![device("p1", "Laptop", false)]);
        let rule = KompozTestRule::new(tini::App);
        tini::ui::send::send(vec![2]);
        rule.wait_for_idle();
        assert_eq!(sends(), vec![(vec![uri(2)], None)]);
    });
}

#[test]
fn send_hidden_without_devices() {
    on_the_ui_thread(|| {
        setup(vec![device("p1", "Laptop", true)]);
        let rule = now_playing();
        // (with a device it shows)
        rule.on_node_with_content_description(&text(Res::string::send_to())).assert_exists();
        for state in [KonrulState::Ready(vec![]), KonrulState::Missing(Reason::NotInstalled)] {
            set_konrul_state(state);
            rule.wait_for_idle();
            rule.on_node_with_content_description(&text(Res::string::send_to())).assert_does_not_exist();
        }
        // (and a send asked for anyway goes nowhere)
        tini::ui::send::send(vec![1]);
        assert!(sends().is_empty());
    });
}

#[test]
fn now_playing_button_sends_the_current_track() {
    on_the_ui_thread(|| {
        setup(vec![device("p1", "Laptop", true)]);
        let rule = now_playing();
        rule.on_node_with_content_description(&text(Res::string::send_to())).perform_click();
        rule.wait_for_idle();
        assert_eq!(sends(), vec![(vec![uri(1)], Some("p1".to_string()))]);
    });
}

#[test]
fn no_send_while_a_transfer_runs() {
    on_the_ui_thread(|| {
        setup(vec![device("d1", "Laptop", true)]);
        script().lock().unwrap().rows = vec![row("running", "")];
        let rule = now_playing();
        transfers::follow(Kind::Send, "t1");
        wait_for_text(&rule, &text(Res::string::cancel()));
        // (the button is there, disabled; a send asked for anyway goes nowhere; the track menu's item is disabled)
        rule.on_node_with_content_description(&text(Res::string::send_to())).assert_is_not_enabled();
        tini::ui::send::send(vec![1]);
        rule.wait_for_idle();
        assert!(sends().is_empty());
        while pop() {}
        set_tab(Tab::Tracks);
        wait_for_text(&rule, "Song 2");
        rule.on_node_with_text("Song 2").perform_touch_input(|t| named_args!(t.long_click()));
        wait_for_text(&rule, &text(Res::string::send_to()));
        rule.on_node_with_text(&text(Res::string::send_to())).assert_is_not_enabled();
        // (once it ended, sending works again)
        script().lock().unwrap().rows = vec![row("done", "")];
        wait_idle(&rule);
        rule.on_node_with_text(&text(Res::string::send_to())).assert_is_enabled().perform_click();
        rule.wait_for_idle();
        assert_eq!(sends(), vec![(vec![uri(2)], Some("d1".to_string()))]);
    });
}

#[test]
fn no_send_button_for_a_remote_track() {
    on_the_ui_thread(|| {
        setup(vec![device("p1", "Laptop", true)]);
        let remote = tini_konrul::RemoteTrack {
            device: "p1".into(),
            item: json!("/m/r.flac"),
            path: "/m/r.flac".into(),
            name: "r.flac".into(),
            size: 1,
            title: "Remote".into(),
            artist: "Ayla".into(),
            album: "Deniz".into(),
            track: 1,
            duration_ms: 1000,
            ..Default::default()
        };
        let id = remote.to_track().id;
        player().know(vec![remote]);
        player().play_list(vec![id], 0);
        let rule = now_playing();
        wait_for_text(&rule, "Remote");
        rule.on_node_with_content_description(&text(Res::string::send_to())).assert_does_not_exist();
    });
}

#[test]
fn sent_transfer_is_followed_and_told() {
    on_the_ui_thread(|| {
        setup(vec![device("d1", "Laptop", true)]);
        script().lock().unwrap().rows = vec![row("running", ""), row("done", "")];
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Ayla");
        tini::ui::send::sent(Some("t1".into()), None);
        let r = transfers::running().expect("the send is followed");
        assert_eq!((r.kind, r.id.as_str()), (Kind::Send, "t1"));
        // (the bar says sending, with the name Konrul gives)
        wait_for_text(&rule, &text(Res::string::cancel()));
        wait_for_text(&rule, "Sent to Laptop");
        assert!(transfers::running().is_none());
    });
}

#[test]
fn failed_send_says_konruls_code() {
    on_the_ui_thread(|| {
        setup(vec![device("d1", "Laptop", true)]);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Ayla");
        tini::ui::send::sent(None, Some("device_offline".into()));
        wait_for_text(&rule, "Couldn't finish: device_offline");
        assert!(transfers::running().is_none());
        // (a failed transfer: the same words)
        script().lock().unwrap().rows = vec![row("failed", "disk_full")];
        tini::ui::send::sent(Some("t1".into()), None);
        wait_for_text(&rule, "Couldn't finish: disk_full");
        wait_idle(&rule);
    });
}

#[test]
fn a_lost_send_says_it_couldnt_finish() {
    on_the_ui_thread(|| {
        setup(vec![device("d1", "Laptop", true)]);
        // (Konrul never has the transfer's row)
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Ayla");
        tini::ui::send::sent(Some("t9".into()), None);
        wait_for_text(&rule, "Couldn't finish.");
        assert!(transfers::running().is_none());
    });
}
