//! The Devices tab: Konrul's paired devices as rows, or what is missing. A fake bridge answers Konrul's `devices`
//! from what the test sets. Its own process: the tests run one after the other on one UI thread (KompozR's).

use kompoz::named_args;
use kompoz::resources::{
    DensityQualifier, LanguageQualifier, RegionQualifier, ResourceEnvironment, StringResource, ThemeQualifier,
    get_string_in, run_blocking,
};
use kompoz::test::{KompozTestRule, has_content_description, has_role, has_text, on_the_ui_thread};
use kompoz::ui::semantics::Role;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use tini::Res;
use tini::konrul::{KonrulState, konrul_state, set_konrul_state};
use tini::platform::{Bridge, Permission, install_bridge};
use tini::ui::shell::{Screen, Tab, pop, set_tab, top};
use tini_library::Track;

/// What Konrul answers to `devices` (`None`: no Konrul), as the result's JSON.
static DEVICES: Mutex<Option<String>> = Mutex::new(None);

struct FakeBridge {
    dir: PathBuf,
}

impl Bridge for FakeBridge {
    fn query_audio(&self) -> Vec<Track> {
        vec![Track { id: 1, uri: "content://media/external/audio/media/1".into(), title: "Song".into(), artist: Some("Ayla".into()), ..Track::default() }]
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
    fn konrul_call(&self, line: &str) -> Option<String> {
        let id = tini_konrul::json::unsigned(kompoz::prelude::Json.try_parse_to_json_element(line).ok()?.get("id"))?;
        let result = DEVICES.lock().unwrap().clone()?;
        Some(format!(r#"{{"id":{id},"result":{result}}}"#))
    }
}

fn install() {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("tini-devices-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        install_bridge(Box::leak(Box::new(FakeBridge { dir: dir.clone() })));
        dir
    });
}

/// Konrul answering `devices` with `json`, the app knowing it already, the shell back at its tabs.
fn setup(json: Option<&str>, state: KonrulState) {
    install();
    *DEVICES.lock().unwrap() = json.map(str::to_string);
    set_konrul_state(state);
    while pop() {}
    set_tab(Tab::Artists);
}

const TWO: &str = r#"[{"id":"p1","name":"Kasım's PC","platform":"linux","online":true,"takes_fling":true},
                      {"id":"p2","name":"Old Tablet","platform":"android","online":false,"takes_fling":false}]"#;

fn two() -> KonrulState {
    KonrulState::Ready(tini_konrul::devices(&kompoz::prelude::Json.parse_to_json_element(TWO)))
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
        timeout_millis = 5_000,
        condition = || !rule.on_all_nodes_with_text(&t2).is_empty()
    ));
}

fn open_devices(rule: &KompozTestRule) {
    let name = text(Res::string::tab_devices());
    let matcher = has_content_description(&name, false, false).or(has_text(&name, false, false).and(has_role(Role::Tab)));
    named_args!(rule.on_node(matcher)).perform_click();
}

#[test]
fn konrul_missing_says_install() {
    on_the_ui_thread(|| {
        setup(None, KonrulState::Missing(tini_konrul::Reason::NotInstalled));
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Ayla");
        open_devices(&rule);
        // (the desktop can't tell it from a Konrul not started: it says start it)
        #[cfg(target_os = "android")]
        wait_for_text(&rule, &text(Res::string::konrul_missing()));
        #[cfg(not(target_os = "android"))]
        wait_for_text(&rule, &text(Res::string::konrul_not_running()));
    });
}

#[test]
fn no_devices_says_pair() {
    on_the_ui_thread(|| {
        setup(Some("[]"), KonrulState::Ready(vec![]));
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Ayla");
        open_devices(&rule);
        wait_for_text(&rule, &text(Res::string::konrul_no_devices()));
    });
}

#[test]
fn devices_list_shows_state() {
    on_the_ui_thread(|| {
        setup(Some(TWO), two());
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Ayla");
        open_devices(&rule);
        wait_for_text(&rule, "Kasım's PC");
        rule.on_node_with_text("Old Tablet").assert_exists();
        rule.on_all_nodes_with_text(&text(Res::string::device_online())).assert_count_equals(1);
        rule.on_all_nodes_with_text(&text(Res::string::device_offline())).assert_count_equals(1);
    });
}

#[test]
fn tapping_a_device_opens_its_page() {
    on_the_ui_thread(|| {
        setup(Some(TWO), two());
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Ayla");
        open_devices(&rule);
        wait_for_text(&rule, "Old Tablet");
        rule.on_node_with_text("Kasım's PC").perform_click();
        rule.wait_for_idle();
        assert_eq!(top(), Screen::Device("p1".into()));
    });
}

#[test]
fn devices_tab_is_enabled() {
    on_the_ui_thread(|| {
        setup(Some(TWO), two());
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Ayla");
        open_devices(&rule);
        rule.wait_for_idle();
        assert_eq!(tini::ui::shell::tab(), Tab::Devices);
        wait_for_text(&rule, "Kasım's PC");
    });
}

#[test]
fn the_tab_asks_konrul_again() {
    on_the_ui_thread(|| {
        // (nothing known, Konrul answering with one device: the tab reads it)
        setup(Some(TWO), KonrulState::Unknown);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Ayla");
        open_devices(&rule);
        wait_for_text(&rule, "Kasım's PC");
        // (a device paired meanwhile shows within the refresh)
        *DEVICES.lock().unwrap() = Some("[]".into());
        rule.advance_time_by(10_500);
        wait_for_text(&rule, &text(Res::string::konrul_no_devices()));
        assert!(matches!(konrul_state(), KonrulState::Ready(v) if v.is_empty()));
    });
}

#[test]
fn apostrophes_in_strings_read_plain() {
    assert_eq!(text(Res::string::konrul_not_allowed()), "Konrul hasn't allowed Tını.");
    assert_eq!(text(Res::string::konrul_not_ready()), "Konrul isn't ready yet.");
}
