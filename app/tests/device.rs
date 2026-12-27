//! A device's page: its music as Konrul gave it (published here as the loader would), the reason a load stopped,
//! the segments over the shared lists, and the covers asked of `media.thumb`. A fake bridge answers Konrul. Its own
//! process: the tests run one after the other on one UI thread (KompozR's).

use kompoz::named_args;
use kompoz::resources::{
    DensityQualifier, LanguageQualifier, RegionQualifier, ResourceEnvironment, StringResource, ThemeQualifier,
    get_string_in, run_blocking,
};
use kompoz::test::{KompozTestRule, on_the_ui_thread};
use kompoz::prelude::{Json, JsonElement, build_json_object};
use tini_konrul::json::{string, unsigned};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use tini::Res;
use tini::konrul::{KonrulState, set_konrul_state};
use tini::platform::{Bridge, Permission, install_bridge};
use tini::remote::{DeviceMusic, set_device_music};
use tini::ui::shell::{Screen, Tab, pop, push, set_tab, top};
use tini_konrul::{Reason, RemoteTrack, remote_album_id, remote_uri};
use tini_library::Track;

/// A 1×1 JPEG's first bytes are enough: the worker writes what it decoded.
const JPEG: &[u8] = &[0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0xff, 0xd9];

fn encode64(bytes: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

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
        let v = Json.try_parse_to_json_element(line).ok()?;
        let id = unsigned(v.get("id"))?;
        let param = |k: &str| v.get("params").and_then(|p| p.get(k)).cloned();
        let result: JsonElement = match string(v.get("method"))? {
            "devices" => Json.parse_to_json_element(r#"[{ "id": "p1", "name": "Kasım's PC", "platform": "linux", "online": true, "takes_fling": true }]"#),
            "media.thumb" => build_json_object(|o| {
                o.put("id", param("id"));
                o.put("image", encode64(JPEG));
            })
            .into(),
            "media.list" if param("device") == Some("p9".into()) => Json.parse_to_json_element(r#"{ "offset": 0, "total": 1, "items": [
                { "id": 9, "name": "9.flac", "path": "/m/9.flac", "size": 1, "title": "Dokuz", "artist": "Cem", "album": "Ada", "track": 1, "duration": 1000 }
            ]}"#),
            _ => return Some(format!(r#"{{"id":{id},"error":{{"code":"not_shared"}}}}"#)),
        };
        Some(
            build_json_object(|o| {
                o.put("id", id);
                o.put("result", result);
            })
            .to_string(),
        )
    }
}

fn install() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("tini-device-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        install_bridge(Box::leak(Box::new(FakeBridge { dir: dir.clone() })));
        dir
    })
    .clone()
}

fn track(path: &str, title: &str, artist: &str, album: &str) -> RemoteTrack {
    RemoteTrack {
        device: "p1".into(),
        item: path.into(),
        path: path.into(),
        name: format!("{title}.flac"),
        size: 1,
        title: title.into(),
        artist: artist.into(),
        album: album.into(),
        track: 1,
        duration_ms: 1000,
        ..Default::default()
    }
}

/// Device `p1` known to the app with `tracks` loaded (and why the loading stopped), the shell on its page.
fn setup(tracks: Vec<RemoteTrack>, error: Option<Reason>) {
    install();
    let devices = tini_konrul::devices(&Json.parse_to_json_element(r#"[{ "id": "p1", "name": "Kasım's PC", "platform": "linux", "online": true }]"#));
    set_konrul_state(KonrulState::Ready(devices));
    let total = tracks.len();
    set_device_music("p1", DeviceMusic::new("p1", tracks, total, true, error));
    while pop() {}
    set_tab(Tab::Devices);
    push(Screen::Device("p1".into()));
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

#[test]
fn device_page_shows_not_shared() {
    on_the_ui_thread(|| {
        setup(vec![track("/m/a.flac", "Rüzgar", "Ayla", "Deniz")], Some(Reason::NotShared));
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, &text(Res::string::device_not_shared()));
        // (what was loaded stays: the tracks' segment shows it)
        rule.on_node_with_text(&text(Res::string::tab_tracks())).perform_click();
        wait_for_text(&rule, "Rüzgar");
    });
}

#[test]
fn device_page_lists_artists_and_albums() {
    on_the_ui_thread(|| {
        setup(
            vec![track("/m/1.flac", "Bir", "Ayla", "Deniz"), track("/m/2.flac", "İki", "Ayla", "Deniz"), track("/m/3.flac", "Üç", "Barış", "Göl")],
            None,
        );
        let rule = KompozTestRule::new(tini::App);
        // (the segment picked stays across pages: an earlier test's may show)
        wait_for_text(&rule, &text(Res::string::tab_artists()));
        rule.on_node_with_text(&text(Res::string::tab_artists())).perform_click();
        wait_for_text(&rule, "Barış");
        rule.on_node_with_text("Ayla").assert_exists();
        rule.on_node_with_text(&text(Res::string::tab_albums())).perform_click();
        wait_for_text(&rule, "Deniz");
        rule.on_node_with_text("Deniz").perform_click();
        rule.wait_for_idle();
        assert_eq!(top(), Screen::DeviceAlbum("p1".into(), remote_album_id("p1", "Ayla", "Deniz")));
        // (the album's page lists its tracks)
        wait_for_text(&rule, "İki");
    });
}

#[test]
fn device_page_says_when_empty() {
    on_the_ui_thread(|| {
        setup(Vec::new(), None);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, &text(Res::string::device_no_music()));
    });
}

#[test]
fn the_page_reads_the_device() {
    on_the_ui_thread(|| {
        install();
        while pop() {}
        push(Screen::Device("p9".into()));
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, &text(Res::string::tab_artists()));
        rule.on_node_with_text(&text(Res::string::tab_artists())).perform_click();
        wait_for_text(&rule, "Cem");
        let m = tini::remote::device_music("p9").unwrap();
        assert_eq!((m.tracks.len(), m.total, m.done, m.error), (1, 1, true, None));
    });
}

#[test]
fn an_errored_device_is_read_again_when_its_page_opens() {
    on_the_ui_thread(|| {
        install();
        // (an earlier reading of p9 stopped with an error: nothing was read)
        set_device_music("p9", DeviceMusic::new("p9", Vec::new(), 0, true, Some(Reason::Offline)));
        while pop() {}
        push(Screen::Device("p9".into()));
        let rule = KompozTestRule::new(tini::App);
        named_args!(rule.wait_until(
            condition_description = Some("p9 read again"),
            timeout_millis = 5_000,
            condition = || tini::remote::device_music("p9").is_some_and(|m| m.error.is_none() && m.done)
        ));
        assert_eq!(tini::remote::device_music("p9").unwrap().tracks.len(), 1);
    });
}

#[test]
fn remote_cover_from_media_thumb() {
    let dir = install();
    let album = remote_album_id("p1", "Ayla", "Deniz");
    let uri = remote_uri("p1", &"/m/a.flac".into());
    assert_eq!(tini::library::cover_path(album, &uri, 192), None);
    let file = dir.join("cache").join("covers").join(format!("{album}-192.jpg"));
    let start = std::time::Instant::now();
    while !file.is_file() && start.elapsed().as_secs() < 5 {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(std::fs::read(&file).unwrap(), JPEG);
    assert_eq!(tini::library::cover_path(album, &uri, 192), Some(file));
}

#[test]
fn device_strings_read_plain() {
    assert_eq!(text(Res::string::device_unreachable()), "The device can't be reached.");
    assert_eq!(text(Res::string::device_loading()), "Loading… %1$d of %2$d");
}
