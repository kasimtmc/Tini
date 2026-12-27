//! The tag editor's page and its menu items: a fake bridge whose tracks are temp copies of the tags samples (the
//! consent asked is recorded, not answered: the edit saved waits, read by the test). Its own process: the tests run
//! one after the other on one UI thread (KompozR's).

use kompoz::named_args;
use kompoz::audio_tags::AudioTags;
use kompoz::resources::{
    DensityQualifier, LanguageQualifier, RegionQualifier, ResourceEnvironment, StringResource, ThemeQualifier,
    get_string_in, run_blocking,
};
use kompoz::test::{KompozTestRule, on_the_ui_thread};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};
use tini::Res;
use tini::platform::{Bridge, Permission, TrackFile, install_bridge};
use tini::player::{Backend, BackendState, Player, install_player};
use tini::tags::{self, Edit};
use tini::ui::shell::{Screen, Tab, pop, push, set_tab, top};
use tini_library::{Library, Track};

#[derive(Default)]
struct Platform {
    /// The tracks' files, by uri.
    files: Vec<(String, PathBuf)>,
    consents: Vec<Vec<String>>,
}

fn platform() -> &'static Mutex<Platform> {
    static P: OnceLock<Mutex<Platform>> = OnceLock::new();
    P.get_or_init(|| Mutex::new(Platform::default()))
}

fn root() -> PathBuf {
    std::env::temp_dir().join(format!("tini-tags-ui-{}", std::process::id()))
}

/// While set, the tracks' files wait to open (the editor's reading kept going).
static GATE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct FakeBridge;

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
        root().join("cache")
    }
    fn data_dir(&self) -> PathBuf {
        root().join("data")
    }
    fn open_track(&self, uri: &str, _: bool) -> Option<TrackFile> {
        while GATE.load(std::sync::atomic::Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let p = platform().lock().unwrap();
        p.files.iter().find(|(u, _)| u == uri).map(|(_, path)| TrackFile::Path(path.clone()))
    }
    fn ask_tags_consent(&self, uris: &[String]) {
        platform().lock().unwrap().consents.push(uris.to_vec());
    }
}

fn uri(id: i64) -> String {
    format!("content://media/external/audio/media/{id}")
}

/// Tracks 1 and 2 (FLAC copies) are album 10's; 3 a raw AAC file (played, its tags not written) of album 20, alone.
fn tracks() -> Vec<Track> {
    let t = |id: i64, name: &str, title: &str, album_id: i64, album: &str| Track {
        id,
        uri: uri(id),
        path: format!("Music/A/{name}"),
        name: name.into(),
        mime: "audio/flac".into(),
        title: title.into(),
        artist: Some("Sia".into()),
        album: Some(album.into()),
        album_id,
        track: id as u32,
        duration_ms: 61_500,
        ..Track::default()
    };
    vec![t(1, "1.flac", "One", 10, "Alb"), t(2, "2.flac", "Two", 10, "Alb"), t(3, "3.aac", "Three", 20, "Other")]
}

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<BackendState>>);

impl Backend for Fake {
    fn open(&self, _: &str) {
        *self.0.borrow_mut() = BackendState::Playing;
    }
    fn play(&self) {}
    fn pause(&self) {}
    fn seek(&self, _: u64) {}
    fn state(&self) -> BackendState {
        self.0.borrow().clone()
    }
    fn position_ms(&self) -> u64 {
        0
    }
    fn duration_ms(&self) -> u64 {
        180_000
    }
}

thread_local! {
    static COUNT: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// A fresh platform: track 1 the FLAC sample as it is, track 2 a copy whose genre is "Pop"; the shell at its tabs.
fn setup() -> Vec<PathBuf> {
    install_bridge(Box::leak(Box::new(FakeBridge)));
    let n = COUNT.with(|c| c.replace(c.get() + 1));
    let dir = root().join(format!("files-{n}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/tone.flac");
    let (one, two) = (dir.join("1.flac"), dir.join("2.flac"));
    std::fs::copy(&sample, &one).unwrap();
    std::fs::copy(&sample, &two).unwrap();
    let mut t = AudioTags::read(&two).unwrap();
    t.set_genre(Some("Pop".into()));
    t.save(&two).unwrap();
    *platform().lock().unwrap() = Platform {
        files: vec![(uri(1), one.clone()), (uri(2), two.clone())],
        consents: Vec::new(),
    };
    // (an edit an earlier test left waiting for its consent let go)
    tags::consented(false);
    let p = Player::with_backend(Box::new(Fake::default()), dir.join("data"), dir.join("cache"));
    p.library_reloaded(Arc::new(Library::new(tracks())));
    install_player(p);
    tini::library::install_library(Library::new(tracks()));
    while pop() {}
    set_tab(Tab::Artists);
    vec![one, two]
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

fn wait_for(rule: &KompozTestRule, what: &str, cond: impl Fn() -> bool) {
    named_args!(rule.wait_until(condition_description = Some(what), timeout_millis = 5_000, condition = cond));
}

fn wait_for_text(rule: &KompozTestRule, t: &str) {
    wait_for(rule, t, || !rule.on_all_nodes_with_text(t).is_empty());
}

fn wait_for_tag(rule: &KompozTestRule, tag: &str) {
    wait_for(rule, tag, || !rule.on_all_nodes_with_tag(tag).is_empty());
}

/// Long-presses the track titled `title` in the Tracks tab: its menu.
fn track_menu(rule: &KompozTestRule, title: &str) {
    wait_for_text(rule, title);
    rule.on_node_with_text(title).perform_touch_input(|t| named_args!(t.long_click()));
    wait_for_text(rule, &text(Res::string::add_to_queue()));
}

/// The editor of track 1, opened from its menu.
fn open_track_editor(rule: &KompozTestRule) {
    track_menu(rule, "One");
    rule.on_node_with_text(&text(Res::string::edit_info())).perform_click();
    wait_for_tag(rule, "tag_title");
}

/// The edit the editor saved, waiting for its consent.
fn saved_edit() -> Option<Edit> {
    tags::pending_edit()
}

#[test]
fn track_menu_offers_edit_info() {
    on_the_ui_thread(|| {
        setup();
        set_tab(Tab::Tracks);
        let rule = KompozTestRule::new(tini::App);
        track_menu(&rule, "One");
        rule.on_node_with_text(&text(Res::string::edit_info())).assert_exists();
        // (a format whose tags Tını doesn't write: none)
        rule.on_node_with_text(&text(Res::string::add_to_queue())).perform_click();
        rule.wait_for_idle();
        track_menu(&rule, "Three");
        assert!(rule.on_all_nodes_with_text(&text(Res::string::edit_info())).is_empty());
    });
}

#[test]
fn remote_track_menu_has_no_edit_info() {
    on_the_ui_thread(|| {
        setup();
        let devices = tini_konrul::devices(&kompoz::prelude::Json.parse_to_json_element(r#"[{ "id": "p1", "name": "PC", "platform": "linux", "online": true }]"#));
        tini::konrul::set_konrul_state(tini::konrul::KonrulState::Ready(devices));
        let remote = tini_konrul::RemoteTrack {
            device: "p1".into(),
            item: "/m/a.flac".into(),
            path: "/m/a.flac".into(),
            name: "a.flac".into(),
            size: 1,
            title: "Rüzgar".into(),
            artist: "Ayla".into(),
            album: "Deniz".into(),
            track: 1,
            duration_ms: 1000,
            ..Default::default()
        };
        tini::remote::set_device_music("p1", tini::remote::DeviceMusic::new("p1", vec![remote], 1, true, None));
        set_tab(Tab::Devices);
        push(Screen::Device("p1".into()));
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, &text(Res::string::tab_tracks()));
        rule.on_node_with_text(&text(Res::string::tab_tracks())).perform_click();
        track_menu(&rule, "Rüzgar");
        assert!(rule.on_all_nodes_with_text(&text(Res::string::edit_info())).is_empty());
    });
}

#[test]
fn album_menu_offers_edit_album() {
    on_the_ui_thread(|| {
        setup();
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Sia");
        push(Screen::Album(10));
        wait_for_tag(&rule, "album_menu");
        rule.on_node_with_tag("album_menu").perform_click();
        wait_for_text(&rule, &text(Res::string::edit_album()));
        rule.on_node_with_text(&text(Res::string::edit_album())).perform_click();
        wait_for_tag(&rule, "tag_album");
        assert_eq!(top(), Screen::TagEditor(vec![1, 2]));
        // (the album's fields only)
        assert!(rule.on_all_nodes_with_tag("tag_title").is_empty());
        assert!(rule.on_all_nodes_with_tag("tag_track").is_empty());
        // An album of a format whose tags Tını doesn't write has no menu to edit it.
        while pop() {}
        push(Screen::Album(20));
        wait_for_text(&rule, &text(Res::string::play()));
        assert!(rule.on_all_nodes_with_tag("album_menu").is_empty());
    });
}

#[test]
fn editor_shows_current_fields() {
    on_the_ui_thread(|| {
        setup();
        set_tab(Tab::Tracks);
        let rule = KompozTestRule::new(tini::App);
        open_track_editor(&rule);
        assert_eq!(top(), Screen::TagEditor(vec![1]));
        rule.on_node_with_tag("tag_title").assert_text_contains("Şarkı Türkçe");
        rule.on_node_with_tag("tag_artist").assert_text_contains("Işıl Ğüneş");
        rule.on_node_with_tag("tag_album").assert_text_contains("Çağ");
        rule.on_node_with_tag("tag_album_artist").assert_text_contains("Öykü");
        rule.on_node_with_tag("tag_track").assert_text_contains("3");
        rule.on_node_with_tag("tag_track_total").assert_text_contains("12");
        rule.on_node_with_tag("tag_disc").assert_text_contains("1");
        rule.on_node_with_tag("tag_disc_total").assert_text_contains("2");
        rule.on_node_with_tag("tag_year").assert_text_contains("1987");
        rule.on_node_with_tag("tag_genre").assert_text_contains("Türk Sanat Müziği");
        named_args!(rule.on_node_with_tag("tag_cover", use_unmerged_tree = true)).assert_exists();
        named_args!(rule.on_node_with_tag("tag_editor_glass", use_unmerged_tree = true)).assert_exists();
    });
}

#[test]
fn album_editor_shows_different_values() {
    on_the_ui_thread(|| {
        setup();
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Sia");
        tini::ui::tag_editor::open_editor(vec![1, 2]);
        wait_for_tag(&rule, "tag_genre");
        // (the genres differ: empty, and told so; the album is shared)
        named_args!(rule.on_node_with_text(&text(Res::string::different_values()), use_unmerged_tree = true))
            .assert_exists();
        rule.on_node_with_tag("tag_album").assert_text_contains("Çağ");
        // Saved untouched, the genre isn't in the edit; the album changed is.
        rule.on_node_with_tag("tag_album").perform_text_replacement("Yeni");
        rule.on_node_with_tag("tag_save").perform_click();
        rule.wait_for_idle();
        let edit = saved_edit().expect("saved");
        assert_eq!(edit, Edit { album: Some(Some("Yeni".into())), ..Edit::default() });
        assert_eq!(platform().lock().unwrap().consents, vec![vec![uri(1), uri(2)]]);
    });
}

#[test]
fn save_sends_only_changed_fields() {
    on_the_ui_thread(|| {
        setup();
        set_tab(Tab::Tracks);
        let rule = KompozTestRule::new(tini::App);
        open_track_editor(&rule);
        rule.on_node_with_tag("tag_artist").perform_text_replacement("Ayla");
        rule.on_node_with_tag("tag_save").perform_click();
        rule.wait_for_idle();
        assert_eq!(saved_edit(), Some(Edit { artist: Some(Some("Ayla".into())), ..Edit::default() }));
        // (and back where it came from)
        assert_eq!(top(), Screen::Tabs);
    });
}

#[test]
fn invalid_track_number_blocks_save() {
    on_the_ui_thread(|| {
        setup();
        set_tab(Tab::Tracks);
        let rule = KompozTestRule::new(tini::App);
        open_track_editor(&rule);
        for bad in ["x", "0", "-2"] {
            rule.on_node_with_tag("tag_track").perform_text_replacement(bad);
            rule.wait_for_idle();
            rule.on_node_with_tag("tag_save").assert_is_not_enabled();
        }
        rule.on_node_with_tag("tag_track").perform_text_replacement("4");
        rule.on_node_with_tag("tag_year").perform_text_replacement("19a7");
        rule.wait_for_idle();
        rule.on_node_with_tag("tag_save").assert_is_not_enabled();
        rule.on_node_with_tag("tag_year").perform_text_replacement("2001");
        rule.wait_for_idle();
        rule.on_node_with_tag("tag_save").assert_is_enabled();
        rule.on_node_with_tag("tag_save").perform_click();
        rule.wait_for_idle();
        assert_eq!(
            saved_edit(),
            Some(Edit { track: Some(Some(4)), year: Some(Some(2001)), ..Edit::default() })
        );
    });
}

#[test]
fn cleared_field_sends_removal() {
    on_the_ui_thread(|| {
        setup();
        set_tab(Tab::Tracks);
        let rule = KompozTestRule::new(tini::App);
        open_track_editor(&rule);
        rule.on_node_with_tag("tag_genre").perform_text_replacement("");
        rule.on_node_with_tag("tag_disc").perform_text_replacement("");
        rule.on_node_with_tag("tag_year").perform_text_replacement("");
        rule.on_node_with_tag("tag_save").perform_click();
        rule.wait_for_idle();
        assert_eq!(
            saved_edit(),
            Some(Edit { genre: Some(None), disc: Some(None), year: Some(None), ..Edit::default() })
        );
    });
}

#[test]
fn remove_cover_and_back_discards() {
    on_the_ui_thread(|| {
        setup();
        set_tab(Tab::Tracks);
        let rule = KompozTestRule::new(tini::App);
        open_track_editor(&rule);
        // Back: nothing saved.
        rule.on_node_with_tag("tag_title").perform_text_replacement("Yok");
        pop();
        rule.wait_for_idle();
        assert_eq!(saved_edit(), None);
        assert!(platform().lock().unwrap().consents.is_empty());
        // The cover removed from its menu.
        open_track_editor(&rule);
        named_args!(rule.on_node_with_tag("tag_cover", use_unmerged_tree = true)).perform_click();
        wait_for_text(&rule, &text(Res::string::remove_cover()));
        rule.on_node_with_text(&text(Res::string::choose_cover())).assert_exists();
        rule.on_node_with_text(&text(Res::string::remove_cover())).perform_click();
        rule.wait_for_idle();
        rule.on_node_with_tag("tag_save").perform_click();
        rule.wait_for_idle();
        assert_eq!(saved_edit(), Some(Edit { cover: Some(None), ..Edit::default() }));
    });
}

#[test]
fn editor_shows_after_its_files_are_read() {
    on_the_ui_thread(|| {
        setup();
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Sia");
        GATE.store(true, std::sync::atomic::Ordering::SeqCst);
        tini::ui::tag_editor::open_editor(vec![1]);
        // (the reading waits on its worker: the tree looked at as it is, idle never reached meanwhile)
        rule.run_without_implicit_wait(|| {
            wait_for_tag(&rule, "tag_loading");
            assert_eq!(top(), Screen::TagEditor(vec![1]));
            assert!(rule.on_all_nodes_with_tag("tag_title").is_empty());
        });
        GATE.store(false, std::sync::atomic::Ordering::SeqCst);
        wait_for_tag(&rule, "tag_title");
        rule.on_node_with_tag("tag_title").assert_text_contains("Şarkı Türkçe");
    });
}

#[test]
fn editor_whose_files_fail_goes_back_and_tells_once() {
    on_the_ui_thread(|| {
        setup();
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Sia");
        platform().lock().unwrap().files.clear();
        let told = tini::ui::shell::messages_told();
        tini::ui::tag_editor::open_editor(vec![1, 2]);
        wait_for(&rule, "back at the tabs", || top() == Screen::Tabs && tini::ui::shell::messages_told() > told);
        rule.wait_for_idle();
        assert_eq!(tini::ui::shell::messages_told(), told + 1);
        assert!(rule.on_all_nodes_with_tag("tag_album").is_empty());
    });
}

#[test]
fn editor_fields_scroll_above_the_keyboard() {
    use kompoz::ui::platform::{Insets, SystemInsets};
    on_the_ui_thread(|| {
        setup();
        set_tab(Tab::Tracks);
        let rule = KompozTestRule::new(tini::App);
        open_track_editor(&rule);
        let bottom = || named_args!(rule.on_node_with_tag("tag_editor_scroll", use_unmerged_tree = true)).get_bounds_in_root().bottom;
        let field_bottom = |tag: &str| rule.on_node_with_tag(tag).get_unclipped_bounds_in_root().bottom;
        // The navigation bar alone: the fields scroll behind it (its padding is the content's), the page to the
        // window's bottom (800 px).
        let bars = SystemInsets { navigation_bars: Insets::new(0, 0, 0, 48), ..Default::default() };
        rule.host().set_system_insets(bars.clone());
        rule.wait_for_idle();
        assert_eq!(bottom(), 800.0);
        // The keyboard up (300 px, over the bar): the scrolling part ends above it, the bar not added again.
        rule.host().set_system_insets(SystemInsets {
            ime: Insets::new(0, 0, 0, 300),
            ime_visible: true,
            ..bars
        });
        rule.wait_for_idle();
        assert_eq!(bottom(), 500.0);
        // The last field scrolls above it, and a field focused is brought into view.
        rule.on_node_with_tag("tag_genre").perform_scroll_to();
        assert!(field_bottom("tag_genre") <= 500.0);
        rule.on_node_with_tag("tag_title").perform_scroll_to();
        rule.on_node_with_tag("tag_genre").request_focus();
        rule.wait_for_idle();
        assert!(field_bottom("tag_genre") <= 500.0, "focused field at {}", field_bottom("tag_genre"));
    });
}

#[test]
fn year_zero_blocks_save() {
    use tini::ui::tag_editor::parse_year;
    assert_eq!(parse_year("0"), Err(()));
    assert_eq!(parse_year("0000"), Err(()));
    assert_eq!(parse_year(" 1987 "), Ok(Some(1987)));
    assert_eq!(parse_year(""), Ok(None));
    on_the_ui_thread(|| {
        setup();
        set_tab(Tab::Tracks);
        let rule = KompozTestRule::new(tini::App);
        open_track_editor(&rule);
        for bad in ["0", "0000"] {
            rule.on_node_with_tag("tag_year").perform_text_replacement(bad);
            rule.wait_for_idle();
            rule.on_node_with_tag("tag_save").assert_is_not_enabled();
        }
        rule.on_node_with_tag("tag_year").perform_text_replacement("2001");
        rule.wait_for_idle();
        rule.on_node_with_tag("tag_save").assert_is_enabled();
    });
}
