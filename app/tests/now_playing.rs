//! The player's screens: the mini player, Now playing and the queue. A fake bridge gives a library of three FLAC
//! tracks of one album; a fake backend records what the player opens and seeks. Its own process: the tests run one
//! after the other on one UI thread (KompozR's), where the installed player lives.

use kompoz::named_args;
use kompoz::resources::{
    DensityQualifier, LanguageQualifier, RegionQualifier, ResourceEnvironment, StringResource, ThemeQualifier,
    get_string_in, run_blocking,
};
use kompoz::prelude::{Json, JsonElement, Offset, build_json_object};
use kompoz::test::{InjectionScope, KompozTestRule, on_the_ui_thread};
use kompoz::ui::input::PointerType;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use kompoz::media_control::{
    EventSink, MediaControlBackend, MediaControlEvent, MediaMetadata, MediaPlaybackStatus, set_media_control_backend,
};
use tini::Res;
use tini::platform::{Bridge, Permission, install_bridge};
use tini::player::{Backend, BackendState, Player, install_player, player};
use tini::remote::controller::{self, Output};
use tini::ui::shell::{Screen, push, top};
use tini_library::{Library, Repeat, Track};

const LENGTH: u64 = 180_000;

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
    /// Album 202's cover only.
    fn cover(&self, album_id: i64, _: &str, _: u32, out: &Path) -> bool {
        album_id == 202 && std::fs::write(out, b"jpeg").is_ok()
    }
    fn cache_dir(&self) -> PathBuf {
        self.dir.join("cache")
    }
    fn data_dir(&self) -> PathBuf {
        self.dir.join("data")
    }
    /// Konrul with one paired device, d1 "Laptop", whose files stream; with the app-message relay while [`RELAY`] is
    /// on (Tını installed on d1, every send delivered; its events not asked of it: a long-poll always pending would
    /// keep the UI from ever being idle, and the tests hand the devices' answers to the controller themselves).
    fn konrul_call(&self, line: &str) -> Option<String> {
        use tini_konrul::json::{string, unsigned};
        let v = Json.try_parse_to_json_element(line).ok()?;
        let id = unsigned(v.get("id"))?;
        let relay = RELAY.load(Ordering::SeqCst);
        let result: JsonElement = match string(v.get("method"))? {
            "devices" => Json.parse_to_json_element(r#"[{ "id": "d1", "name": "Laptop", "platform": "linux", "online": true, "takes_fling": true }]"#),
            "files.stream" => build_json_object(|o| {
                o.put("size", 1);
                o.put("url", STREAM_URL);
            })
            .into(),
            "status" if relay => Json.parse_to_json_element(r#"{ "api_version": 6, "ready": true, "device_id": "me", "features": ["files.stream", "apps.relay"] }"#),
            "apps.has" if relay => build_json_object(|o| {
                o.put("installed", string(v.get("params").and_then(|p| p.get("device"))) == Some("d1"));
                o.put("running", true);
            })
            .into(),
            "apps.send" if relay => {
                SENDS.fetch_add(1, Ordering::SeqCst);
                Json.parse_to_json_element("{}")
            }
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

const STREAM_URL: &str = "http://127.0.0.1:1/token/r.flac";

/// Whether the fake Konrul has the app-message relay ("apps.relay").
static RELAY: AtomicBool = AtomicBool::new(false);
/// How many `apps.send` it was asked.
static SENDS: AtomicUsize = AtomicUsize::new(0);

fn dir() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("tini-now-playing-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        install_bridge(Box::leak(Box::new(FakeBridge { dir: dir.clone() })));
        dir
    })
}

fn uri(id: i64) -> String {
    format!("content://media/external/audio/media/{id}")
}

/// One album of three FLAC tracks (44.1 kHz, 16-bit), without a cover; track 4 alone in album 202, with one.
fn tracks() -> Vec<Track> {
    (1..=4)
        .map(|id| Track {
            id,
            uri: uri(id),
            path: format!("/storage/emulated/0/Music/Album/{id}.flac"),
            name: format!("{id}.flac"),
            mime: "audio/flac".into(),
            title: format!("Song {id}"),
            artist: Some("Ayla".into()),
            album: Some(if id == 4 { "Covered".into() } else { "First Light".into() }),
            album_id: if id == 4 { 202 } else { 101 },
            track: id as u32,
            duration_ms: LENGTH,
            sample_rate: 44_100,
            bits_per_sample: 16,
            ..Track::default()
        })
        .collect()
}

#[derive(Default)]
struct FakeState {
    opens: Vec<String>,
    seeks: Vec<u64>,
    state: BackendState,
    position: u64,
    /// The length isn't known yet (a stream not opened): the duration is 0.
    no_length: bool,
}

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<FakeState>>);

impl Fake {
    fn opens(&self) -> Vec<String> {
        self.0.borrow().opens.clone()
    }
    fn seeks(&self) -> Vec<u64> {
        self.0.borrow().seeks.clone()
    }
}

impl Backend for Fake {
    fn open(&self, uri: &str) {
        let mut s = self.0.borrow_mut();
        s.opens.push(uri.to_string());
        s.position = 0;
        s.state = BackendState::Playing;
    }
    fn play(&self) {
        self.0.borrow_mut().state = BackendState::Playing;
    }
    fn pause(&self) {
        self.0.borrow_mut().state = BackendState::Paused;
    }
    fn seek(&self, ms: u64) {
        let mut s = self.0.borrow_mut();
        s.seeks.push(ms);
        s.position = ms;
    }
    fn state(&self) -> BackendState {
        self.0.borrow().state.clone()
    }
    fn position_ms(&self) -> u64 {
        self.0.borrow().position
    }
    fn duration_ms(&self) -> u64 {
        if self.0.borrow().no_length { 0 } else { LENGTH }
    }
}

thread_local! {
    static COUNT: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// A fresh player on a fake backend, knowing the library, installed on this thread; the shell back at its tabs.
/// `queued`: the three tracks playing from the first.
fn setup(queued: bool) -> Fake {
    let root = dir().join(format!("player-{}", COUNT.with(|c| c.replace(c.get() + 1))));
    let fake = Fake::default();
    let p = Player::with_backend(Box::new(fake.clone()), root.join("data"), root.join("cache"));
    p.library_reloaded(Arc::new(Library::new(tracks())));
    if queued {
        p.play_list(vec![1, 2, 3], 0);
    }
    install_player(p);
    // (no relay, no remote: an earlier test's let go)
    relay(false);
    // (the queue as the test set it: not the saved one restored on the binary's first read of the library)
    tini::library::skip_restore();
    while tini::ui::shell::pop() {}
    tini::ui::shell::set_tab(tini::ui::shell::Tab::Artists);
    fake
}

/// The string as the test host shows it (in English, whatever the machine's language).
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
    named_args!(rule.wait_until(condition_description = Some(what), timeout_millis = 5_000, condition = condition));
}

fn wait_for_text(rule: &KompozTestRule, t: &str) {
    wait_for(rule, t, || !rule.on_all_nodes_with_text(t).is_empty());
}

fn wait_for_tag(rule: &KompozTestRule, tag: &str) {
    wait_for(rule, tag, || !rule.on_all_nodes_with_tag(tag).is_empty());
}

/// The app, its library read, showing `screen`.
fn app_at(screen: Screen) -> KompozTestRule {
    let rule = KompozTestRule::new(tini::App);
    wait_for_text(&rule, "Ayla");
    push(screen);
    rule.wait_for_idle();
    rule
}

#[test]
fn mini_player_appears_when_queued() {
    on_the_ui_thread(|| {
        setup(false);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Ayla");
        rule.on_node_with_tag("mini_player").assert_does_not_exist();

        player().play_list(vec![1, 2, 3], 0);
        wait_for_tag(&rule, "mini_player");
        rule.on_node_with_text("Song 1").assert_exists();
        // Playing: its button pauses.
        rule.on_node_with_content_description(&text(Res::string::pause())).perform_click();
        rule.wait_for_idle();
        assert!(!player().is_playing());
        rule.on_node_with_content_description(&text(Res::string::play())).assert_exists();

        // A tap opens Now playing (where it doesn't show).
        rule.on_node_with_tag("mini_player").perform_click();
        rule.wait_for_idle();
        assert_eq!(top(), Screen::NowPlaying);
        rule.on_node_with_tag("mini_player").assert_does_not_exist();
    });
}

#[test]
fn mini_player_shows_over_a_page() {
    on_the_ui_thread(|| {
        setup(false);
        let rule = app_at(Screen::Artist(Some("Ayla".into())));
        rule.on_node_with_tag("mini_player").assert_does_not_exist();
        player().play_list(vec![1, 2, 3], 0);
        wait_for_tag(&rule, "mini_player");
        rule.on_node_with_tag("mini_player").perform_click();
        rule.wait_for_idle();
        assert_eq!(top(), Screen::NowPlaying);
    });
}

#[test]
fn now_playing_shows_format_line() {
    on_the_ui_thread(|| {
        setup(true);
        let rule = app_at(Screen::NowPlaying);
        wait_for_text(&rule, "FLAC · 44.1 kHz · 16-bit");
        rule.on_node_with_text("Song 1").assert_exists();
        rule.on_node_with_text("First Light").assert_exists();
        // Elapsed and total.
        rule.on_node_with_text("0:00").assert_exists();
        rule.on_node_with_text("3:00").assert_exists();
        // Next moves on; the queue button opens the queue.
        rule.on_node_with_content_description(&text(Res::string::next())).perform_click();
        wait_for_text(&rule, "Song 2");
        rule.on_node_with_content_description(&text(Res::string::queue())).perform_click();
        rule.wait_for_idle();
        assert_eq!(top(), Screen::Queue);
    });
}

#[test]
fn play_pause_tells_its_name_in_a_tooltip_under_the_mouse() {
    on_the_ui_thread(|| {
        setup(true);
        let rule = app_at(Screen::NowPlaying);
        wait_for_text(&rule, "FLAC · 44.1 kHz · 16-bit");
        let label = [text(Res::string::pause()), text(Res::string::play())]
            .into_iter()
            .find(|l| !rule.on_all_nodes_with_content_description(l).is_empty())
            .expect("play or pause");
        let button = rule.on_all_nodes_with_content_description(&label);
        let at = button.get(button.len() - 1).get_unclipped_bounds_in_root().center();
        rule.on_node_with_text(&label).assert_does_not_exist();
        // The mouse over it: its name at once, while it stays.
        rule.host().pointer_move(at, -1, 0);
        rule.advance_frame();
        rule.advance_time_by(300);
        rule.on_node_with_text(&label).assert_exists();
        rule.host().pointer_exit();
        rule.advance_time_by(1600);
        rule.wait_for_idle();
        rule.on_node_with_text(&label).assert_does_not_exist();
    });
}

#[test]
fn repeat_cycles_off_all_one() {
    on_the_ui_thread(|| {
        setup(true);
        let rule = app_at(Screen::NowPlaying);
        wait_for_tag(&rule, "repeat");
        assert_eq!(player().repeat(), Repeat::Off);
        rule.on_node_with_content_description(&text(Res::string::repeat_off())).assert_exists();
        for (want, label) in [
            (Repeat::All, Res::string::repeat_all()),
            (Repeat::One, Res::string::repeat_one()),
            (Repeat::Off, Res::string::repeat_off()),
        ] {
            rule.on_node_with_tag("repeat").perform_click();
            rule.wait_for_idle();
            assert_eq!(player().repeat(), want);
            rule.on_node_with_content_description(&text(label)).assert_exists();
        }
    });
}

#[test]
fn seek_bar_drag_seeks_on_release() {
    on_the_ui_thread(|| {
        let fake = setup(true);
        let rule = app_at(Screen::NowPlaying);
        wait_for_tag(&rule, "seek_bar");
        let bar = rule.on_node_with_tag("seek_bar");
        bar.perform_touch_input(|s| {
            let y = s.center_y();
            s.down(Offset::new(s.width() as f32 * 0.1, y));
            for f in [0.2, 0.3, 0.4, 0.5] {
                s.move_to(Offset::new(s.width() as f32 * f, y));
            }
        });
        rule.wait_for_idle();
        // Dragging: the time follows the thumb, nothing is sought.
        assert!(fake.seeks().is_empty(), "{:?}", fake.seeks());
        assert!(rule.on_all_nodes_with_text("0:00").is_empty());
        bar.perform_touch_input(|s| s.up());
        rule.wait_for_idle();
        let seeks = fake.seeks();
        assert_eq!(seeks.len(), 1, "{seeks:?}");
        // (about the middle: the thumb's half width off the track's ends)
        assert!((70_000..=110_000).contains(&seeks[0]), "{seeks:?}");
    });
}

/// Drags `tag`'s node from a tenth of its width to its middle and lets go.
fn drag_to_middle(rule: &KompozTestRule, tag: &str) {
    rule.on_node_with_tag(tag).perform_touch_input(|s| {
        let y = s.center_y();
        s.down(Offset::new(s.width() as f32 * 0.1, y));
        for f in [0.2, 0.3, 0.4, 0.5] {
            s.move_to(Offset::new(s.width() as f32 * f, y));
        }
        s.up();
    });
    rule.wait_for_idle();
}

#[test]
fn spectrum_bar_replaces_the_seek_bar_when_on() {
    on_the_ui_thread(|| {
        setup(true);
        tini::settings::change(|s| s.spectrum_bar = false);
        let rule = app_at(Screen::NowPlaying);
        wait_for_tag(&rule, "seek_bar");
        rule.on_node_with_tag("spectrum_bar").assert_does_not_exist();
        // (turned on while the screen shows: the bar changes at once)
        tini::settings::change(|s| s.spectrum_bar = true);
        wait_for_tag(&rule, "spectrum_bar");
        rule.on_node_with_tag("seek_bar").assert_does_not_exist();
        tini::settings::change(|s| s.spectrum_bar = false);
        wait_for_tag(&rule, "seek_bar");
    });
}

#[test]
fn dragging_the_record_seeks() {
    on_the_ui_thread(|| {
        let fake = setup(true);
        tini::settings::change(|s| s.spectrum_bar = true);
        let rule = app_at(Screen::NowPlaying);
        wait_for_tag(&rule, "spectrum_bar");
        drag_to_middle(&rule, "spectrum_bar");
        let seeks = fake.seeks();
        tini::settings::change(|s| s.spectrum_bar = false);
        assert_eq!(seeks.len(), 1, "{seeks:?}");
        assert!((70_000..=110_000).contains(&seeks[0]), "{seeks:?}");
    });
}

#[test]
fn a_drag_without_a_duration_does_nothing() {
    on_the_ui_thread(|| {
        let fake = setup(false);
        fake.0.borrow_mut().no_length = true;
        tini::settings::change(|s| s.spectrum_bar = true);
        let rule = app_at(Screen::NowPlaying);
        // (nor in its tags: a length nowhere; after the app's own read of the library)
        let unknown: Vec<Track> = tracks().into_iter().map(|t| Track { duration_ms: 0, ..t }).collect();
        player().library_reloaded(Arc::new(Library::new(unknown)));
        player().play_list(vec![1, 2, 3], 0);
        wait_for_tag(&rule, "spectrum_bar");
        assert_eq!(player().duration_ms(), 0);
        drag_to_middle(&rule, "spectrum_bar");
        let seeks = fake.seeks();
        tini::settings::change(|s| s.spectrum_bar = false);
        // (no length: nothing to seek in, not even to the start)
        assert!(seeks.is_empty(), "{seeks:?}");
    });
}

#[test]
fn queue_tap_jumps() {
    on_the_ui_thread(|| {
        let fake = setup(true);
        let rule = app_at(Screen::Queue);
        wait_for_text(&rule, "Song 3");
        rule.on_node_with_text("Song 3").perform_click();
        rule.wait_for_idle();
        assert_eq!(player().current_index(), Some(2));
        assert_eq!(fake.opens().last(), Some(&uri(3)));
    });
}

#[test]
fn queue_swipe_removes_and_keeps_current() {
    on_the_ui_thread(|| {
        let fake = setup(true);
        player().jump(1);
        let opens = fake.opens().len();
        let rule = app_at(Screen::Queue);
        wait_for_tag(&rule, "queue_1");
        // The current track is marked.
        rule.on_node_with_tag("current").assert_text_contains("Song 2");
        rule.on_node_with_tag("queue_1").perform_touch_input(|s| s.swipe_left());
        wait_for(&rule, "the row gone", || player().queue_ids() == vec![2, 3]);
        rule.wait_for_idle();
        assert_eq!(player().current().map(|t| t.id), Some(2));
        assert_eq!(player().current_index(), Some(0));
        // Nothing opened again: the current track plays on.
        assert_eq!(fake.opens().len(), opens);
        rule.on_node_with_text("Song 1").assert_does_not_exist();
    });
}

/// Whether something opaque is drawn over `tag`'s row and no taller than it (a background of its own, hiding the
/// page's: the page's own is as tall as the screen).
fn covered_by_an_opaque_rect(rule: &KompozTestRule, tag: &str) -> bool {
    let row = rule.on_node_with_tag(tag).get_bounds_in_root();
    let canvas = rule.draw();
    canvas.rects.iter().zip(&canvas.rect_colors).any(|(r, c)| {
        let wide = r.width() >= row.width() * 0.9 && r.height() >= row.height() * 0.9 && r.height() <= row.height() + 1.0;
        let within = r.left <= row.left + 1.0 && r.top <= row.top + 1.0 && r.right >= row.right - 1.0 && r.bottom >= row.bottom - 1.0;
        wide && within && c.alpha() > 0.99
    })
}

#[test]
fn queue_rows_rest_on_the_pages_background() {
    on_the_ui_thread(|| {
        setup(true);
        player().jump(1);
        let rule = app_at(Screen::Queue);
        wait_for_tag(&rule, "queue_1");
        assert!(!covered_by_an_opaque_rect(&rule, "queue_1"));
        assert!(!covered_by_an_opaque_rect(&rule, "queue_3"));
        // (the current track keeps its highlight)
        assert!(covered_by_an_opaque_rect(&rule, "current"));
    });
}

#[test]
fn queue_shows_a_remote_track() {
    on_the_ui_thread(|| {
        setup(true);
        let r = tini_konrul::RemoteTrack {
            device: "d1".into(),
            item: 8.into(),
            path: "/home/k/Music/q.flac".into(),
            name: "q.flac".into(),
            size: 1,
            title: "Queued Far".into(),
            artist: "Cem".into(),
            album: "Away".into(),
            track: 1,
            duration_ms: LENGTH,
            ..Default::default()
        };
        let id = r.to_track().id;
        player().know(vec![r]);
        player().add(&[id]);
        let rule = app_at(Screen::Queue);
        let tag = format!("queue_{id}");
        wait_for_tag(&rule, &tag);
        rule.on_node_with_tag(&tag).assert_text_contains("Queued Far");
        rule.on_node_with_text("Cem").assert_exists();
        // Swiped away, it leaves the queue.
        rule.on_node_with_tag(&tag).perform_touch_input(|s| s.swipe_left());
        wait_for(&rule, "the remote row gone", || player().queue_ids() == vec![1, 2, 3]);
        // Queued again and tapped, it plays.
        player().add(&[id]);
        wait_for_tag(&rule, &tag);
        rule.on_node_with_text("Queued Far").perform_click();
        rule.wait_for_idle();
        assert_eq!(player().current().map(|t| t.id), Some(id));
        rule.on_node_with_tag("current").assert_text_contains("Queued Far");
    });
}

#[test]
fn time_format_hours() {
    use tini::ui::seek_bar::format_time;
    assert_eq!(format_time(3_725_000), "1:02:05");
    assert_eq!(format_time(65_000), "1:05");
    assert_eq!(format_time(0), "0:00");
    assert_eq!(format_time(59_999), "0:59");
}

#[test]
fn elapsed_time_follows_playback() {
    on_the_ui_thread(|| {
        let fake = setup(true);
        let rule = app_at(Screen::NowPlaying);
        wait_for_text(&rule, "0:00");
        // The position moves without any change of the player: read again within half a second.
        fake.0.borrow_mut().position = 42_000;
        rule.advance_time_by(600);
        rule.on_node_with_text("0:42").assert_exists();
    });
}

#[test]
fn queue_handle_drag_moves_row() {
    on_the_ui_thread(|| {
        setup(true);
        let rule = app_at(Screen::Queue);
        wait_for_text(&rule, "Song 3");
        let handle = text(Res::string::drag_to_reorder());
        let row = rule.on_node_with_text("Song 2").get_bounds_in_root().height();
        // The first row's handle, dragged down past the next two rows' middles (a frame between moves, as a finger).
        // (the handle's description is merged into its row: the handle is the row's last 48 dp, less its end padding)
        let at = rule.on_all_nodes_with_content_description(&handle).get(0).get_bounds_in_root();
        let (x, y) = (at.right - 28.0, (at.top + at.bottom) / 2.0);
        let host = rule.host();
        host.pointer_down(Offset::new(x, y), -1, 0, PointerType::Touch);
        for step in 1..=30 {
            rule.advance_frame();
            host.pointer_move(Offset::new(x, y + row * 2.4 * step as f32 / 30.0), -1, 0);
        }
        rule.advance_frame();
        rule.advance_frame();
        host.pointer_up(Offset::new(x, y + row * 2.4), -1, 0);
        rule.wait_for_idle();
        assert_eq!(player().queue_ids(), vec![2, 3, 1]);
        // The current track moved with its row.
        assert_eq!(player().current().map(|t| t.id), Some(1));
        assert_eq!(player().current_index(), Some(2));
    });
}

#[test]
fn swiping_one_copy_keeps_the_other() {
    on_the_ui_thread(|| {
        setup(true);
        // Track 3 twice: two rows.
        player().add(&[3]);
        let rule = app_at(Screen::Queue);
        wait_for(&rule, "two copies", || rule.on_all_nodes_with_tag("queue_3").len() == 2);
        rule.on_all_nodes_with_tag("queue_3").get(0).perform_touch_input(|s| s.swipe_left());
        wait_for(&rule, "one copy gone", || player().queue_ids() == vec![1, 2, 3]);
        rule.wait_for_idle();
        // The other copy shows where it belongs, not swiped off with the first.
        let left = rule.on_node_with_tag("queue_3").assert_is_displayed().get_bounds_in_root().left;
        assert!(left.abs() < 1.0, "{left}");
    });
}

#[test]
fn backdrop_is_the_blurred_cover() {
    on_the_ui_thread(|| {
        setup(false);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Ayla");
        // A track whose album has a cover: it lands (on the covers' worker), the backdrop shows it.
        player().play_list(vec![4], 0);
        push(Screen::NowPlaying);
        wait_for_tag(&rule, "np_backdrop");
        // One without: the screen's usual ground, following the track change.
        player().play_list(vec![1, 2, 3], 0);
        wait_for(&rule, "no backdrop", || rule.on_all_nodes_with_tag("np_backdrop").is_empty());
        rule.on_node_with_text("Song 1").assert_exists();
    });
}

#[test]
fn now_playing_says_where_from() {
    on_the_ui_thread(|| {
        let fake = setup(false);
        tini::konrul::set_konrul_state(tini::konrul::KonrulState::Ready(vec![tini_konrul::Device {
            id: "d1".into(),
            name: "Laptop".into(),
            platform: "linux".into(),
            online: true,
            takes_fling: true,
        }]));
        let r = tini_konrul::RemoteTrack {
            device: "d1".into(),
            item: 7.into(),
            path: "/home/k/Music/r.flac".into(),
            name: "r.flac".into(),
            size: 1,
            title: "Far Song".into(),
            artist: "Ayla".into(),
            album: "Away".into(),
            track: 1,
            duration_ms: LENGTH,
            ..Default::default()
        };
        let id = r.to_track().id;
        player().know(vec![r]);
        player().play_list(vec![id], 0);
        let rule = app_at(Screen::NowPlaying);
        wait_for_text(&rule, "From Laptop");
        rule.on_node_with_text("Far Song").assert_exists();
        rule.on_node_with_text("Away").assert_exists();
        // The format only: no sample rate is known.
        rule.on_node_with_text("FLAC").assert_exists();
        // Its stream URL asked for on a worker, and opened.
        wait_for(&rule, "the stream opened", || fake.opens() == vec![STREAM_URL.to_string()]);
        // A local track says nothing of a device.
        player().play_list(vec![1], 0);
        wait_for_text(&rule, "Song 1");
        assert!(rule.on_all_nodes_with_text("From Laptop").is_empty());
    });
}

/// A key pressed and let go, sent as the desktop's window sends it (its own key handlers around the focused path):
/// the key down, its typed character (a KEY_TYPED event), the key up.
fn press(rule: &KompozTestRule, key: kompoz::ui::input::Key) {
    use kompoz::ui::input::{KeyEvent, KeyEventType, KeyModifiers};
    handlers(rule);
    let none = KeyModifiers::None;
    let down = KeyEvent::new(key, KeyEventType::KeyDown, none);
    rule.host().send_key_event(down);
    rule.host().send_key_event(KeyEvent::with_code_point(key, KeyEventType::Unknown, down.utf16_code_point, none));
    rule.host().send_key_event(KeyEvent::new(key, KeyEventType::KeyUp, none));
    rule.wait_for_idle();
}

/// The desktop window's key handlers, as main.rs gives them.
fn handlers(rule: &KompozTestRule) {
    rule.host().set_window_key_handlers(Some((
        Rc::new(tini::ui::shell::window_key_preview),
        Rc::new(tini::ui::shell::window_key),
    )));
}

/// Space held: its key going down `downs` times (the keyboard's repeats), each with its typed character, then up.
fn hold_space(rule: &KompozTestRule, downs: usize) {
    use kompoz::ui::input::{Key, KeyEvent, KeyEventType, KeyModifiers};
    handlers(rule);
    let none = KeyModifiers::None;
    for _ in 0..downs {
        rule.host().send_key_event(KeyEvent::new(Key::Spacebar, KeyEventType::KeyDown, none));
        rule.host().send_key_event(KeyEvent::with_code_point(Key::Spacebar, KeyEventType::Unknown, ' ' as i32, none));
        rule.wait_for_idle();
    }
    rule.host().send_key_event(KeyEvent::new(Key::Spacebar, KeyEventType::KeyUp, none));
    rule.wait_for_idle();
}

#[test]
fn space_held_toggles_once() {
    on_the_ui_thread(|| {
        setup(true);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Ayla");
        assert!(player().is_playing());
        hold_space(&rule, 3);
        assert!(!player().is_playing(), "held: paused once");
        hold_space(&rule, 4);
        assert!(player().is_playing(), "held again: played once");
        // A focused button takes the press (its click on the key going up); the repeats reach neither it nor the
        // player.
        assert!(rule.host().move_focus(kompoz::ui::focus::FocusDirection::Next));
        assert!(rule.host().focused_node().is_some());
        let before = top();
        hold_space(&rule, 3);
        assert!(player().is_playing(), "the button's Space, not the player's");
        assert_ne!(top(), before, "the button clicked once");
    });
}

#[test]
fn space_toggles_play_pause() {
    use kompoz::ui::input::Key;
    on_the_ui_thread(|| {
        setup(true);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Ayla");
        assert!(player().is_playing());
        press(&rule, Key::Spacebar);
        assert!(!player().is_playing(), "Space pauses");
        press(&rule, Key::Spacebar);
        assert!(player().is_playing(), "Space plays");
        // With the search field focused, Space is a space; playback stays as it was.
        push(Screen::Search);
        wait_for_tag(&rule, "search_field");
        rule.on_node_with_tag("search_field").assert_is_focused();
        press(&rule, Key::A);
        press(&rule, Key::Spacebar);
        press(&rule, Key::B);
        rule.on_node_with_tag("search_field").assert_text_contains("a b");
        assert!(player().is_playing(), "Space typed, not played");
    });
}

/// The system's media center as a test's: what it was told, and its sink for the commands.
#[derive(Default)]
struct FakeCenter {
    configured: Mutex<Option<(String, String)>>,
    metadata: Mutex<Vec<MediaMetadata>>,
    states: Mutex<Vec<(MediaPlaybackStatus, Option<i64>)>>,
    sink: Mutex<Option<EventSink>>,
}

impl MediaControlBackend for FakeCenter {
    fn configure(&self, bus_name: &str, display_name: &str) {
        *self.configured.lock().unwrap() = Some((bus_name.into(), display_name.into()));
    }
    fn set_metadata(&self, metadata: &MediaMetadata) {
        self.metadata.lock().unwrap().push(metadata.clone());
    }
    fn set_playback_state(&self, status: MediaPlaybackStatus, position_ms: Option<i64>) {
        self.states.lock().unwrap().push((status, position_ms));
    }
    fn set_volume(&self, _: f64) {}
    fn start(&self, events: EventSink) -> bool {
        *self.sink.lock().unwrap() = Some(events);
        true
    }
    fn stop(&self) {
        *self.sink.lock().unwrap() = None;
    }
}

impl FakeCenter {
    fn last(&self) -> MediaMetadata {
        self.metadata.lock().unwrap().last().cloned().unwrap_or_default()
    }
    fn status(&self) -> Option<MediaPlaybackStatus> {
        self.states.lock().unwrap().last().map(|s| s.0)
    }
    /// A command of the media center, told from its own thread as the real one's are.
    fn send(&self, event: MediaControlEvent) {
        let sink = self.sink.lock().unwrap().clone().expect("the app listens");
        std::thread::spawn(move || sink(event)).join().unwrap();
    }
}

#[test]
fn media_control_hears_toggle() {
    on_the_ui_thread(|| {
        let center = Arc::new(FakeCenter::default());
        set_media_control_backend(Some(center.clone()));
        let fake = setup(true);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Ayla");
        // Tını's name on the bus and in the panel (once the window has shown).
        wait_for(&rule, "registered", || center.sink.lock().unwrap().is_some());
        assert_eq!(
            center.configured.lock().unwrap().clone(),
            Some(("org.mpris.MediaPlayer2.com.plyg.tini".to_string(), "Tını".to_string()))
        );
        // What plays, told.
        wait_for(&rule, "the metadata", || center.last().title.as_deref() == Some("Song 1"));
        let m = center.last();
        assert_eq!(m.artist.as_deref(), Some("Ayla"));
        assert_eq!(m.album.as_deref(), Some("First Light"));
        assert_eq!(m.duration, Some(LENGTH as i64));
        assert_eq!(m.cover_url, None, "album 101 has no cover");
        wait_for(&rule, "playing told", || center.status() == Some(MediaPlaybackStatus::PLAYING));
        // Its commands move the player.
        center.send(MediaControlEvent::Toggle);
        wait_for(&rule, "toggled", || !player().is_playing());
        wait_for(&rule, "paused told", || center.status() == Some(MediaPlaybackStatus::PAUSED));
        center.send(MediaControlEvent::Play);
        wait_for(&rule, "played", || player().is_playing());
        center.send(MediaControlEvent::Pause);
        wait_for(&rule, "paused", || !player().is_playing());
        center.send(MediaControlEvent::Play);
        wait_for(&rule, "played again", || player().is_playing());
        center.send(MediaControlEvent::Next);
        wait_for(&rule, "the next track told", || center.last().title.as_deref() == Some("Song 2"));
        center.send(MediaControlEvent::SetPosition { position_ms: 30_000 });
        wait_for(&rule, "the seek", || fake.seeks().contains(&30_000));
        center.send(MediaControlEvent::Previous);
        wait_for(&rule, "back at the start", || fake.seeks().contains(&0));
        // A track with a cover: its cached file, as a file:// address.
        player().play_list(vec![4], 0);
        wait_for(&rule, "the cover told", || {
            center.last().title.as_deref() == Some("Song 4")
                && center.last().cover_url.is_some_and(|u| u.starts_with("file:///") && u.ends_with(".jpg"))
        });
        drop(rule);
        set_media_control_backend(None);
    });
}

// ---- the output picker ----

/// The fake Konrul's relay `on` or off, asked again; the controller fresh (an earlier send done first).
fn relay(on: bool) {
    RELAY.store(on, Ordering::SeqCst);
    tini::remote::relay::forget();
    controller::settle();
    controller::reset();
}

/// Laptop's track `n` (its own path).
fn far(n: u32) -> tini_konrul::RemoteTrack {
    tini_konrul::RemoteTrack {
        device: "d1".into(),
        item: n.into(),
        path: format!("/home/k/Music/far{n}.flac"),
        name: format!("far{n}.flac"),
        size: 1,
        title: format!("Far {n}"),
        artist: "Cem".into(),
        album: "Away".into(),
        track: n,
        duration_ms: LENGTH,
        ..Default::default()
    }
}

/// Laptop's tracks 1 and 2 queued, the first playing; Konrul knowing Laptop.
fn queue_far() {
    tini::konrul::set_konrul_state(tini::konrul::KonrulState::Ready(vec![tini_konrul::Device {
        id: "d1".into(),
        name: "Laptop".into(),
        platform: "linux".into(),
        online: true,
        takes_fling: true,
    }]));
    let ids: Vec<i64> = [far(1), far(2)].iter().map(|r| r.to_track().id).collect();
    player().know(vec![far(1), far(2)]);
    player().play_list(ids, 0);
}

fn ack(ok: bool, pending: bool, error: Option<&str>) -> tini_konrul::Message {
    tini_konrul::Message::Ack(tini_konrul::Ack { ok, pending, error: error.map(str::to_string) })
}

/// Laptop's `state`: its track `n`, at 42 s, playing.
fn far_state(n: u32) -> tini_konrul::Message {
    tini_konrul::Message::State(tini_konrul::State {
        path: far(n).path,
        title: format!("Far {n}"),
        artist: "Cem".into(),
        album: "Away".into(),
        duration_ms: LENGTH,
        position_ms: 42_000,
        playing: true,
        volume: 1.0,
        at_ms: 1,
        ..Default::default()
    })
}

fn output_name() -> String {
    text(Res::string::output())
}

/// The output button tapped, then `choice` in its menu.
fn pick(rule: &KompozTestRule, choice: &str) {
    wait_for(rule, "the output button", || !rule.on_all_nodes_with_content_description(&output_name()).is_empty());
    rule.on_node_with_content_description(&output_name()).perform_click();
    let item = format!("output_{choice}");
    wait_for_tag(rule, &item);
    rule.on_node_with_tag(&item).perform_click();
    rule.wait_for_idle();
}

/// Now playing (in `rule`) sending the music to Laptop, which takes it and tells its state.
fn play_on_laptop(rule: &KompozTestRule) {
    pick(rule, "d1");
    controller::settle();
    assert!(matches!(controller::output(), Output::Remote { ref device, .. } if device == "d1"));
    assert!(SENDS.load(Ordering::SeqCst) > 0, "the play sent");
    controller::handle("d1", ack(true, false, None));
    controller::handle("d1", far_state(2));
    rule.wait_for_idle();
}

#[test]
fn output_button_for_any_track() {
    on_the_ui_thread(|| {
        // A local track, Laptop has Tını: the button (this device's music can play there too).
        setup(true);
        relay(true);
        let rule = app_at(Screen::NowPlaying);
        wait_for_text(&rule, "Song 1");
        wait_for(&rule, "the output button", || !rule.on_all_nodes_with_content_description(&output_name()).is_empty());
        // Laptop's track, Laptop has Tını: the button, its name in a tooltip.
        queue_far();
        wait_for_text(&rule, "Far 1");
        wait_for(&rule, "the output button", || !rule.on_all_nodes_with_content_description(&output_name()).is_empty());
        drop(rule);

        // Konrul without the relay: none for Laptop's track either.
        setup(false);
        queue_far();
        let rule = app_at(Screen::NowPlaying);
        wait_for_text(&rule, "Far 1");
        controller::settle();
        rule.wait_for_idle();
        assert!(rule.on_all_nodes_with_content_description(&output_name()).is_empty());
    });
}

/// The picker and the line in `rule` (any window): this device first, the current one marked; Laptop chosen, said under the album
/// and in the mini player; this device chosen again, the music back here.
fn picker_plays_on_laptop(rule: &KompozTestRule) {
    wait_for_text(rule, "Far 1");
    rule.on_node_with_tag("remote_line").assert_does_not_exist();
    // The menu: this device, marked, then Laptop.
    wait_for(rule, "the output button", || !rule.on_all_nodes_with_content_description(&output_name()).is_empty());
    rule.on_node_with_content_description(&output_name()).perform_click();
    wait_for_tag(rule, "output_here");
    rule.on_node_with_tag("output_here").assert_text_contains(&text(Res::string::output_this_device()));
    rule.on_node_with_tag("output_d1").assert_text_contains("Laptop");
    let here = rule.on_node_with_tag("output_here").get_unclipped_bounds_in_root();
    let laptop = rule.on_node_with_tag("output_d1").get_unclipped_bounds_in_root();
    assert!(here.top < laptop.top, "this device first");
    rule.on_node_with_tag("output_here").assert_is_selected();
    rule.on_node_with_tag("output_d1").assert_is_not_selected();
    rule.on_node_with_tag("output_d1").perform_click();
    rule.wait_for_idle();
    controller::settle();
    controller::handle("d1", ack(true, false, None));
    controller::handle("d1", far_state(2));
    wait_for_text(rule, "Playing on Laptop");
    rule.on_node_with_tag("remote_line").assert_text_contains("Playing on Laptop");
    // What Laptop plays.
    wait_for_text(rule, "Far 2");
    assert!(!player().is_playing(), "silent here");
    // Laptop marked now.
    rule.on_node_with_content_description(&output_name()).perform_click();
    wait_for_tag(rule, "output_here");
    rule.on_node_with_tag("output_d1").assert_is_selected();
    rule.on_node_with_tag("output_here").assert_is_not_selected();
    rule.host().send_key_event(kompoz::ui::input::KeyEvent::new(
        kompoz::ui::input::Key::Escape,
        kompoz::ui::input::KeyEventType::KeyDown,
        kompoz::ui::input::KeyModifiers::None,
    ));
    rule.wait_for_idle();
    // The mini player says it too.
    tini::ui::shell::pop();
    wait_for_tag(rule, "mini_player");
    wait_for_text(rule, "Playing on Laptop");
    rule.on_node_with_tag("mini_player").assert_text_contains("Playing on Laptop");
    rule.on_node_with_tag_unmerged("mini_remote_line").assert_text_contains("Playing on Laptop");
    // This device again: Laptop's last state taken, the music here.
    push(Screen::NowPlaying);
    rule.wait_for_idle();
    pick(rule, "here");
    controller::settle();
    // (taking it back, Laptop's last state awaited: it no longer says the music plays there)
    rule.wait_for_idle();
    assert!(rule.on_all_nodes_with_text("Playing on Laptop").is_empty(), "not while taking it back");
    controller::handle("d1", far_state(2));
    wait_for(rule, "back here", || controller::output() == Output::Here);
    wait_for(rule, "the line gone", || rule.on_all_nodes_with_tag("remote_line").is_empty());
}

#[test]
fn choosing_a_device_shows_playing_on() {
    on_the_ui_thread(|| {
        setup(false);
        relay(true);
        queue_far();
        let rule = app_at(Screen::NowPlaying);
        picker_plays_on_laptop(&rule);
    });
}

#[test]
fn choosing_a_device_in_a_wide_window() {
    on_the_ui_thread(|| {
        setup(false);
        relay(true);
        queue_far();
        tini::ui::shell::set_rail_when_wide(true);
        let rule = KompozTestRule::with_viewport(tini::App, kompoz::prelude::IntSize::new(1_000, 800));
        wait_for_text(&rule, "Ayla");
        push(Screen::NowPlaying);
        rule.wait_for_idle();
        picker_plays_on_laptop(&rule);
        drop(rule);
        tini::ui::shell::set_rail_when_wide(false);
    });
}

#[test]
fn lost_dims_controls_and_says_so() {
    on_the_ui_thread(|| {
        setup(false);
        relay(true);
        queue_far();
        let rule = app_at(Screen::NowPlaying);
        wait_for_text(&rule, "Far 1");
        play_on_laptop(&rule);
        wait_for_text(&rule, "Playing on Laptop");
        rule.on_node_with_tag("controls").assert_exists();
        rule.on_node_with_tag("controls_dimmed").assert_does_not_exist();
        // Silent for 20 s: lost, said, the controls dimmed.
        controller::tick(std::time::Instant::now() + std::time::Duration::from_secs(21));
        wait_for_text(&rule, &text(Res::string::connection_lost()));
        rule.on_node_with_tag("controls_dimmed").assert_exists();
        rule.on_node_with_tag("controls").assert_does_not_exist();
        // The output button still there: this device can be chosen.
        rule.on_node_with_content_description(&output_name()).assert_exists();
        // Back: as before.
        controller::handle("d1", far_state(2));
        wait_for_text(&rule, "Playing on Laptop");
        rule.on_node_with_tag("controls").assert_exists();
    });
}

#[test]
fn waiting_line_while_pending() {
    on_the_ui_thread(|| {
        setup(false);
        relay(true);
        queue_far();
        let rule = app_at(Screen::NowPlaying);
        wait_for_text(&rule, "Far 1");
        pick(&rule, "d1");
        controller::settle();
        controller::handle("d1", ack(false, true, None));
        wait_for_text(&rule, "Waiting for approval on Laptop");
        rule.on_node_with_tag("remote_line").assert_text_contains("Waiting for approval on Laptop");
        // Allowed: playing there.
        controller::handle("d1", ack(true, false, None));
        wait_for_text(&rule, "Playing on Laptop");
    });
}

/// A handoff's failure: its name, how it fails, what the snackbar says.
type Case = (&'static str, Box<dyn Fn()>, String);

#[test]
fn error_snackbars() {
    use std::time::{Duration, Instant};
    on_the_ui_thread(|| {
        setup(false);
        relay(true);
        queue_far();
        let rule = app_at(Screen::NowPlaying);
        wait_for_text(&rule, "Far 1");
        let cases: [Case; 4] = [
            ("unreachable", Box::new(|| controller::tick(Instant::now() + Duration::from_secs(11))), text(Res::string::remote_unreachable())),
            (
                "no answer",
                Box::new(|| {
                    controller::handle("d1", ack(false, true, None));
                    controller::tick(Instant::now() + Duration::from_secs(61));
                }),
                text(Res::string::no_answer()),
            ),
            ("refused", Box::new(|| controller::handle("d1", ack(false, false, Some("refused")))), "Laptop didn't allow it".to_string()),
            ("missing", Box::new(|| controller::handle("d1", ack(false, false, Some("missing")))), text(Res::string::remote_track_missing())),
        ];
        for (what, fail, said) in cases {
            wait_for(&rule, "playing", || player().is_playing());
            pick(&rule, "d1");
            controller::settle();
            fail();
            controller::settle();
            wait_for(&rule, what, || !rule.on_all_nodes_with_text(&said).is_empty());
            // Here again, the music playing on here, the button still offered.
            wait_for(&rule, "back here", || controller::output() == Output::Here);
            wait_for(&rule, "playing here", || player().is_playing());
            rule.on_node_with_tag("remote_line").assert_does_not_exist();
        }
    });
}

#[test]
fn unreachable_device_never_says_playing_on() {
    use std::time::{Duration, Instant};
    on_the_ui_thread(|| {
        setup(false);
        relay(true);
        queue_far();
        let rule = app_at(Screen::NowPlaying);
        wait_for_text(&rule, "Far 1");
        wait_for(&rule, "playing", || player().is_playing());
        pick(&rule, "d1");
        controller::settle();
        // Asked, no answer yet: nothing says it plays there, through the 10 s wait.
        assert!(matches!(controller::output(), Output::Remote { ref device, .. } if device == "d1"));
        let start = Instant::now();
        for s in [0, 3, 6, 9] {
            controller::tick(start + Duration::from_secs(s));
            rule.wait_for_idle();
            assert!(rule.on_all_nodes_with_text("Playing on Laptop").is_empty(), "at {s} s");
            rule.on_node_with_tag("remote_line").assert_does_not_exist();
        }
        // The wait over: unreachable, said once, still never "playing on".
        controller::tick(start + Duration::from_secs(11));
        wait_for_text(&rule, &text(Res::string::remote_unreachable()));
        assert!(rule.on_all_nodes_with_text("Playing on Laptop").is_empty());
        wait_for(&rule, "back here", || controller::output() == Output::Here);
    });
}

#[test]
fn remote_volume_in_the_output_menu() {
    on_the_ui_thread(|| {
        setup(false);
        relay(true);
        queue_far();
        let rule = app_at(Screen::NowPlaying);
        wait_for_text(&rule, "Far 1");
        let volume = text(Res::string::volume());
        // Playing here: the menu has no volume.
        wait_for(&rule, "the output button", || !rule.on_all_nodes_with_content_description(&output_name()).is_empty());
        rule.on_node_with_content_description(&output_name()).perform_click();
        wait_for_tag(&rule, "output_here");
        assert!(rule.on_all_nodes_with_content_description(&volume).is_empty());
        rule.host().send_key_event(kompoz::ui::input::KeyEvent::new(
            kompoz::ui::input::Key::Escape,
            kompoz::ui::input::KeyEventType::KeyDown,
            kompoz::ui::input::KeyModifiers::None,
        ));
        rule.wait_for_idle();
        // Playing on Laptop (at its full volume): the menu's slider shows Laptop's volume and sets it.
        play_on_laptop(&rule);
        wait_for_text(&rule, "Playing on Laptop");
        rule.on_node_with_content_description(&output_name()).perform_click();
        wait_for_tag(&rule, "remote_volume");
        rule.on_node_with_content_description(&volume).assert_exists();
        let sends = SENDS.load(Ordering::SeqCst);
        let slider = rule.on_node_with_tag("remote_volume");
        slider.perform_touch_input(|s| {
            let y = s.center_y();
            s.down(Offset::new(s.width() as f32 * 0.95, y));
            s.move_to(Offset::new(s.width() as f32 * 0.6, y));
            s.move_to(Offset::new(s.width() as f32 * 0.3, y));
        });
        rule.wait_for_idle();
        // (dragging: nothing sent yet)
        controller::settle();
        assert_eq!(SENDS.load(Ordering::SeqCst), sends);
        slider.perform_touch_input(|s| s.up());
        rule.wait_for_idle();
        controller::settle();
        assert_eq!(SENDS.load(Ordering::SeqCst), sends + 1, "one volume sent, as it is let go");
        let v = controller::volume();
        assert!((0.15..=0.45).contains(&v), "{v}");
        assert_eq!(player().volume(), 1.0, "this device's own volume untouched");
        // Laptop's next state says another volume: the slider follows it.
        controller::handle("d1", tini_konrul::Message::State(tini_konrul::State {
            volume: 0.9,
            ..match far_state(2) {
                tini_konrul::Message::State(s) => s,
                _ => unreachable!(),
            }
        }));
        rule.wait_for_idle();
        assert!((controller::volume() - 0.9).abs() < 1e-6);
        rule.on_node_with_tag("remote_volume")
            .assert_range_info_equals(kompoz::ui::semantics::ProgressBarRangeInfo::new(0.9, 0.0..=1.0, 0));
    });
}
