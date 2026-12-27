//! The Playlists tab and a playlist's page: a fake bridge keeps the playlist files in memory, a fake backend records
//! what the player opens. Its own process: the tests run one after the other on one UI thread (KompozR's).

use kompoz::named_args;
use kompoz::prelude::Offset;
use kompoz::ui::input::PointerType;
use kompoz::resources::{
    DensityQualifier, LanguageQualifier, RegionQualifier, ResourceEnvironment, StringResource, ThemeQualifier,
    get_string_in, run_blocking,
};
use kompoz::test::{InjectionScope, KompozTestRule, has_content_description, on_the_ui_thread};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};
use tini::Res;
use tini::platform::{Bridge, Permission, PlaylistFile, Written, install_bridge};
use tini::player::{Backend, BackendState, Player, install_player, player};
use tini::playlists;
use tini::ui::shell::{Screen, Tab, pop, push, set_tab};
use tini_library::{Library, Track};

#[derive(Default)]
struct Files {
    files: Vec<(PlaylistFile, Vec<u8>)>,
    /// The renames asked (id, new file name) and the files moved to the trash.
    renamed: Vec<(String, String)>,
    trashed: Vec<String>,
    /// The pictures (path, bytes) and how many times the platform's picker was asked for.
    pictures: Vec<(String, Vec<u8>)>,
    picks: u32,
    /// The sizes album covers were asked in.
    cover_sizes: Vec<u32>,
}

fn files() -> &'static Mutex<Files> {
    static F: OnceLock<Mutex<Files>> = OnceLock::new();
    F.get_or_init(|| Mutex::new(Files::default()))
}

struct FakeBridge;

impl Bridge for FakeBridge {
    fn query_audio(&self) -> Vec<Track> {
        let mut all = tracks();
        if FOUR.load(std::sync::atomic::Ordering::SeqCst) {
            all.extend(four_tracks());
        }
        all
    }
    fn permission(&self) -> Permission {
        Permission::Granted
    }
    fn request_permission(&self) {}
    fn open_app_settings(&self) {}
    fn cover(&self, _: i64, _: &str, size: u32, _: &Path) -> bool {
        files().lock().unwrap().cover_sizes.push(size);
        false
    }
    fn cache_dir(&self) -> PathBuf {
        std::env::temp_dir().join(format!("tini-pl-ui-{}", std::process::id())).join("cache")
    }
    fn data_dir(&self) -> PathBuf {
        std::env::temp_dir().join(format!("tini-pl-ui-{}", std::process::id())).join("data")
    }
    fn playlists(&self) -> Vec<PlaylistFile> {
        files().lock().unwrap().files.iter().map(|(f, _)| f.clone()).collect()
    }
    fn read_playlist(&self, id: &str) -> Option<Vec<u8>> {
        files().lock().unwrap().files.iter().find(|(f, _)| f.id == id).map(|(_, b)| b.clone())
    }
    fn write_playlist(&self, id: Option<&str>, name: &str, text: &str) -> Written {
        let mut f = files().lock().unwrap();
        match id {
            Some(id) => {
                let slot = f.files.iter_mut().find(|(p, _)| p.id == id).unwrap();
                slot.1 = text.as_bytes().to_vec();
                Written::Done(id.into())
            }
            None => {
                let id = format!("content://files/{name}");
                f.files.push((PlaylistFile { id: id.clone(), name: name.into(), own: true }, text.as_bytes().to_vec()));
                Written::Done(id)
            }
        }
    }
    fn rename_playlist(&self, id: &str, name: &str) -> Written {
        let mut f = files().lock().unwrap();
        f.renamed.push((id.into(), name.into()));
        let slot = f.files.iter_mut().find(|(p, _)| p.id == id).unwrap();
        slot.0.name = name.into();
        slot.0.id = format!("content://files/{name}");
        Written::Done(slot.0.id.clone())
    }
    fn trash_playlist(&self, id: &str) -> Written {
        let mut f = files().lock().unwrap();
        f.trashed.push(id.into());
        f.files.retain(|(p, _)| p.id != id);
        Written::Done(id.into())
    }
    fn ask_consent(&self, _: &str, _: bool) {}
    fn read_image(&self, path: &str) -> Option<Vec<u8>> {
        files().lock().unwrap().pictures.iter().find(|(p, _)| p == path).map(|(_, b)| b.clone())
    }
    fn trash_image(&self, path: &str) -> Written {
        files().lock().unwrap().pictures.retain(|(p, _)| p != path);
        Written::Done(path.into())
    }
    fn pick_image(&self) {
        files().lock().unwrap().picks += 1;
    }
}

fn tracks() -> Vec<Track> {
    [(1, "Music/A/1.flac", "One"), (2, "Music/B/2.flac", "Two"), (3, "Music/B/3.flac", "Three")]
        .into_iter()
        .map(|(id, path, title)| Track {
            id,
            uri: format!("content://media/external/audio/media/{id}"),
            path: path.into(),
            name: path.rsplit('/').next().unwrap().into(),
            mime: "audio/flac".into(),
            title: title.into(),
            artist: Some("Sia".into()),
            duration_ms: 61_500,
            // (two and three are an album's, in this order)
            album: (id > 1).then(|| "Alb".to_string()),
            album_id: if id > 1 { 7 } else { 0 },
            track: id as u32,
            ..Track::default()
        })
        .collect()
}

#[derive(Default)]
struct FakeState {
    opens: Vec<String>,
    state: BackendState,
}

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<FakeState>>);

impl Backend for Fake {
    fn open(&self, uri: &str) {
        let mut s = self.0.borrow_mut();
        s.opens.push(uri.to_string());
        s.state = BackendState::Playing;
    }
    fn play(&self) {}
    fn pause(&self) {
        self.0.borrow_mut().state = BackendState::Paused;
    }
    fn seek(&self, _: u64) {}
    fn state(&self) -> BackendState {
        self.0.borrow().state.clone()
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

/// A fresh player on a fake backend and these files (`name`, own, bytes); the shell at its tabs.
fn setup(lists: Vec<(&str, bool, &[u8])>) -> Fake {
    FOUR.store(false, std::sync::atomic::Ordering::SeqCst);
    install_bridge(Box::leak(Box::new(FakeBridge)));
    *files().lock().unwrap() = Files {
        renamed: Vec::new(),
        trashed: Vec::new(),
        pictures: Vec::new(),
        picks: 0,
        cover_sizes: Vec::new(),
        files: lists
            .into_iter()
            .map(|(name, own, bytes)| {
                (PlaylistFile { id: format!("content://files/{name}"), name: name.into(), own }, bytes.to_vec())
            })
            .collect(),
    };
    let root = std::env::temp_dir()
        .join(format!("tini-pl-ui-player-{}-{}", std::process::id(), COUNT.with(|c| c.replace(c.get() + 1))));
    let fake = Fake::default();
    let p = Player::with_backend(Box::new(fake.clone()), root.join("data"), root.join("cache"));
    p.library_reloaded(Arc::new(Library::new(tracks())));
    install_player(p);
    tini::library::install_library(Library::new(tracks()));
    playlists::reload();
    tini::ui::add_to_playlist::close();
    while pop() {}
    set_tab(Tab::Artists);
    fake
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

fn id(name: &str) -> String {
    format!("content://files/{name}")
}

fn file_text(name: &str) -> String {
    let f = files().lock().unwrap();
    String::from_utf8(f.files.iter().find(|(p, _)| p.name == name).unwrap().1.clone()).unwrap()
}

const LIST: &[u8] = b"#EXTM3U\n#EXTINF:1,One\n../A/1.flac\n#EXTINF:1,Gone song\n../Gone/x.mp3\n#EXTINF:1,Two\n../B/2.flac\n";

#[test]
fn playlists_tab_lists_files() {
    on_the_ui_thread(|| {
        setup(vec![("Yol.m3u8", true, LIST), ("Ev.m3u8", true, b"#EXTM3U\n../A/1.flac\n")]);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Sia");
        named_args!(rule.on_node(has_content_description(&text(Res::string::tab_playlists()), false, false)))
            .perform_click();
        wait_for_text(&rule, "Yol");
        rule.on_node_with_text("Ev").assert_exists();
        rule.on_node_with_text("3 tracks").assert_exists();
        rule.on_node_with_text("1 track").assert_exists();
        rule.on_node_with_text("Yol").perform_click();
        wait_for_text(&rule, &text(Res::string::play()));
        assert_eq!(tini::ui::shell::top(), Screen::Playlist(id("Yol.m3u8")));
    });
}

#[test]
fn page_plays_resolved_tracks_only() {
    on_the_ui_thread(|| {
        let fake = setup(vec![("Yol.m3u8", true, LIST)]);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Sia");
        push(Screen::Playlist(id("Yol.m3u8")));
        wait_for_text(&rule, &text(Res::string::play()));
        rule.on_node_with_text(&text(Res::string::playlist_missing())).assert_exists();
        rule.on_node_with_text(&text(Res::string::play())).perform_click();
        rule.wait_for_idle();
        assert_eq!(player().queue_ids(), vec![1, 2]);
        assert_eq!(fake.0.borrow().opens.len(), 1);
    });
}

#[test]
fn swipe_removes_from_the_file() {
    on_the_ui_thread(|| {
        setup(vec![("Yol.m3u8", true, LIST)]);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Sia");
        push(Screen::Playlist(id("Yol.m3u8")));
        wait_for_text(&rule, "Gone song");
        rule.on_node_with_tag("playlist_row_1").perform_touch_input(|s| s.swipe_left());
        wait_for(&rule, "the line gone", || !file_text("Yol.m3u8").contains("Gone"));
        assert_eq!(file_text("Yol.m3u8"), "#EXTM3U\n#EXTINF:1,One\n../A/1.flac\n#EXTINF:1,Two\n../B/2.flac\n");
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

/// Whether a see-through tint is drawn over all of `tag`'s row.
fn tinted(rule: &KompozTestRule, tag: &str) -> bool {
    let row = rule.on_node_with_tag(tag).get_bounds_in_root();
    let canvas = rule.draw();
    canvas.rects.iter().zip(&canvas.rect_colors).any(|(r, c)| {
        let fits = r.height() <= row.height() + 1.0;
        let within = r.left <= row.left + 1.0 && r.top <= row.top + 1.0 && r.right >= row.right - 1.0 && r.bottom >= row.bottom - 1.0;
        fits && within && c.alpha() > 0.0 && c.alpha() < 0.5
    })
}

/// Whether something opaque of a row's height is drawn where `tag`'s row is now (more than a pixel of it).
fn opaque_under(rule: &KompozTestRule, tag: &str) -> bool {
    let row = rule.on_node_with_tag(tag).get_bounds_in_root();
    let canvas = rule.draw();
    canvas.rects.iter().zip(&canvas.rect_colors).any(|(r, c)| {
        let row_high = r.height() <= row.height() + 1.0 && r.top <= row.top + 1.0 && r.bottom >= row.bottom - 1.0;
        let overlap = r.right.min(row.right) - r.left.max(row.left);
        row_high && overlap > 1.0 && c.alpha() > 0.99
    })
}

#[test]
fn a_resting_row_has_no_background_of_its_own() {
    on_the_ui_thread(|| {
        setup(vec![("Yol.m3u8", true, LIST), ("Latin.m3u", false, LIST)]);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Sia");
        push(Screen::Playlist(id("Yol.m3u8")));
        wait_for_text(&rule, "Gone song");
        // (an editable list's row at rest, with its swipe wrapper: nothing red behind it either)
        assert!(!covered_by_an_opaque_rect(&rule, "playlist_row_1"));
        assert!(rule.on_all_nodes_with_content_description(&text(Res::string::remove_from_playlist())).is_empty());
        // Swiped a little, it is tinted, the ground still showing through, and the red only in the strip it uncovered.
        rule.on_node_with_tag("playlist_row_1").perform_touch_input(|s| {
            s.down(s.center());
            s.move_by(Offset::new(-60.0, 0.0));
        });
        rule.wait_for_idle();
        assert!(!covered_by_an_opaque_rect(&rule, "playlist_row_1"));
        assert!(tinted(&rule, "playlist_row_1"));
        assert!(!opaque_under(&rule, "playlist_row_1"), "nothing opaque (the red) under the swiped row");
        rule.on_node_with_tag("playlist_row_1").perform_touch_input(|s| s.up());
        pop();
        push(Screen::Playlist(id("Latin.m3u")));
        wait_for_text(&rule, "Gone song");
        assert!(!covered_by_an_opaque_rect(&rule, "playlist_row_1"));
    });
}

#[test]
fn read_only_list_has_no_handles() {
    on_the_ui_thread(|| {
        setup(vec![("Latin.m3u", false, b"#EXTM3U\n#EXTINF:1,Caf\xe9\n../A/1.flac\n")]);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Sia");
        push(Screen::Playlist(id("Latin.m3u")));
        wait_for_text(&rule, &text(Res::string::playlist_read_only()));
        assert!(named_args!(rule.on_all_nodes_with_tag("drag_handle", use_unmerged_tree = true)).is_empty());
    });
}

#[test]
fn editable_list_has_handles_and_a_drag_moves() {
    on_the_ui_thread(|| {
        setup(vec![("Yol.m3u8", true, b"#EXTM3U\n../A/1.flac\n../B/2.flac\n../B/3.flac\n")]);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Sia");
        push(Screen::Playlist(id("Yol.m3u8")));
        wait_for_text(&rule, &text(Res::string::play()));
        wait_for(&rule, "handles", || named_args!(rule.on_all_nodes_with_tag("drag_handle", use_unmerged_tree = true)).len() == 3);
        let row = rule.on_node_with_tag("playlist_row_1").get_bounds_in_root().height();
        let at = named_args!(rule.on_all_nodes_with_tag("drag_handle", use_unmerged_tree = true)).get(0).get_bounds_in_root();
        let (x, y) = ((at.left + at.right) / 2.0, (at.top + at.bottom) / 2.0);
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
        assert_eq!(file_text("Yol.m3u8"), "#EXTM3U\n../B/2.flac\n../B/3.flac\n../A/1.flac\n");
    });
}

#[test]
fn tab_pill_has_six_tabs() {
    on_the_ui_thread(|| {
        setup(vec![]);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Sia");
        assert_eq!(tini::ui::shell::TABS.len(), 6);
        assert_eq!(rule.on_node_with_tag("tab_pill").on_children().len(), 6);
    });
}

/// Swipes away the first line of `$bytes`' list; the file keeps the rest and the line that took its place shows.
macro_rules! swipe_first_leaves_twin {
    ($bytes:expr, $after:expr) => {
        on_the_ui_thread(|| {
            setup(vec![("Yol.m3u8", true, $bytes)]);
            let rule = KompozTestRule::new(tini::App);
            wait_for_text(&rule, "Sia");
            push(Screen::Playlist(id("Yol.m3u8")));
            wait_for_text(&rule, "Two");
            rule.on_node_with_tag("playlist_row_0").perform_touch_input(|s| s.swipe_left());
            wait_for(&rule, "the line gone", || file_text("Yol.m3u8") == $after);
            rule.wait_for_idle();
            rule.on_node_with_tag("playlist_row_0").assert_is_displayed();
            let left = rule.on_node_with_tag("playlist_row_0").get_bounds_in_root().left;
            assert!(left >= 0.0, "the twin was left swiped away: {left}");
        })
    };
}

#[test]
fn swiping_a_copy_leaves_its_twin_in_place() {
    swipe_first_leaves_twin!(b"#EXTM3U\n../A/1.flac\n../A/1.flac\n../B/2.flac\n", "#EXTM3U\n../A/1.flac\n../B/2.flac\n");
}

#[test]
fn swiping_a_missing_line_leaves_its_twin_in_place() {
    swipe_first_leaves_twin!(
        b"#EXTM3U\n#EXTINF:1,Gone\n../G/x.mp3\n#EXTINF:1,Gone\n../H/y.mp3\n../B/2.flac\n",
        "#EXTM3U\n#EXTINF:1,Gone\n../H/y.mp3\n../B/2.flac\n"
    );
}

/// Opens the add-to-playlist picker's name field and creates `name` there.
fn type_name_and_create(rule: &KompozTestRule, name: &str) {
    wait_for_text(rule, &text(Res::string::new_playlist()));
    rule.on_node_with_text(&text(Res::string::new_playlist())).perform_click();
    wait_for(rule, "the name field", || !rule.on_all_nodes_with_tag("playlist_name").is_empty());
    rule.on_node_with_tag("playlist_name").perform_text_input(name);
    rule.on_node_with_text(&text(Res::string::create())).perform_click();
    rule.wait_for_idle();
}

#[test]
fn track_menu_adds_to_an_existing_list() {
    on_the_ui_thread(|| {
        setup(vec![("Yol.m3u8", true, b"#EXTM3U\n../A/1.flac\n")]);
        set_tab(Tab::Tracks);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Two");
        rule.on_node_with_text("Two").perform_touch_input(|t| named_args!(t.long_click()));
        wait_for_text(&rule, &text(Res::string::add_to_playlist_menu()));
        rule.on_node_with_text(&text(Res::string::add_to_playlist_menu())).perform_click();
        wait_for_text(&rule, "Yol");
        rule.on_node_with_text("Yol").perform_click();
        wait_for_text(&rule, "Added to Yol");
        assert_eq!(file_text("Yol.m3u8"), "#EXTM3U\n../A/1.flac\n#EXTINF:61,Sia - Two\n../B/2.flac\n");
        assert!(rule.on_all_nodes_with_text(&text(Res::string::new_playlist())).is_empty());
    });
}

#[test]
fn album_page_creates_a_new_list() {
    on_the_ui_thread(|| {
        setup(vec![]);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Sia");
        push(Screen::Album(7));
        wait_for_text(&rule, &text(Res::string::play()));
        rule.on_node_with_content_description(&text(Res::string::add_all_to_playlist())).perform_click();
        type_name_and_create(&rule, "Albüm");
        wait_for_text(&rule, "Added to Albüm");
        let body = file_text("Albüm.m3u8");
        assert!(body.starts_with("#EXTM3U\n"), "{body}");
        let (two, three) = (body.find("../B/2.flac").unwrap(), body.find("../B/3.flac").unwrap());
        assert!(two < three && !body.contains("1.flac"), "{body}");
    });
}

#[test]
fn queue_saved_as_a_list() {
    on_the_ui_thread(|| {
        setup(vec![]);
        player().play_list(vec![2, 1], 0);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Sia");
        push(Screen::Queue);
        wait_for(&rule, "the save button", || {
            !rule.on_all_nodes_with_content_description(&text(Res::string::save_queue_as_playlist())).is_empty()
        });
        rule.on_node_with_content_description(&text(Res::string::save_queue_as_playlist())).perform_click();
        // (it opens straight on the name)
        wait_for(&rule, "the name field", || !rule.on_all_nodes_with_tag("playlist_name").is_empty());
        rule.on_node_with_tag("playlist_name").perform_text_input("Sıra");
        rule.on_node_with_text(&text(Res::string::create())).perform_click();
        wait_for_text(&rule, "Added to Sıra");
        let body = file_text("Sıra.m3u8");
        let (two, one) = (body.find("../B/2.flac").unwrap(), body.find("../A/1.flac").unwrap());
        assert!(two < one, "{body}");
        assert!(!body.contains("3.flac"), "{body}");
    });
}

#[test]
fn remote_track_menu_has_no_add_to_playlist() {
    on_the_ui_thread(|| {
        setup(vec![]);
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
        wait_for_text(&rule, "Rüzgar");
        rule.on_node_with_text("Rüzgar").perform_touch_input(|t| named_args!(t.long_click()));
        wait_for_text(&rule, &text(Res::string::add_to_queue()));
        assert!(rule.on_all_nodes_with_text(&text(Res::string::add_to_playlist_menu())).is_empty());
    });
}

#[test]
fn existing_name_keeps_the_dialog_open() {
    on_the_ui_thread(|| {
        setup(vec![("Yol.m3u8", true, b"#EXTM3U\n")]);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Sia");
        push(Screen::Album(7));
        wait_for_text(&rule, &text(Res::string::play()));
        rule.on_node_with_content_description(&text(Res::string::add_all_to_playlist())).perform_click();
        type_name_and_create(&rule, "yol");
        wait_for_text(&rule, &text(Res::string::playlist_exists()));
        rule.on_node_with_tag("playlist_name").assert_exists();
        assert_eq!(files().lock().unwrap().files.len(), 1);
    });
}

/// Opens the page of `Yol.m3u8` and its overflow menu.
fn open_page_menu(rule: &KompozTestRule) {
    wait_for_text(rule, "Sia");
    push(Screen::Playlist(id("Yol.m3u8")));
    wait_for(rule, "the menu button", || !rule.on_all_nodes_with_tag("playlist_menu").is_empty());
    rule.on_node_with_tag("playlist_menu").perform_click();
}

#[test]
fn rename_from_the_page() {
    on_the_ui_thread(|| {
        setup(vec![("Yol.m3u8", true, LIST)]);
        let rule = KompozTestRule::new(tini::App);
        open_page_menu(&rule);
        wait_for_text(&rule, &text(Res::string::rename()));
        rule.on_node_with_text(&text(Res::string::rename())).perform_click();
        wait_for(&rule, "the name field", || !rule.on_all_nodes_with_tag("playlist_name").is_empty());
        rule.on_node_with_tag("playlist_name").perform_text_replacement("Yeni");
        rule.on_node_with_text(&text(Res::string::rename())).perform_click();
        wait_for(&rule, "the file renamed", || files().lock().unwrap().renamed.len() == 1);
        assert_eq!(files().lock().unwrap().renamed, vec![(id("Yol.m3u8"), "Yeni.m3u8".to_string())]);
        wait_for(&rule, "the dialog gone", || rule.on_all_nodes_with_tag("playlist_name").is_empty());
        // (the page follows the list to its new name)
        wait_for_text(&rule, "Yeni");
        rule.on_node_with_text(&text(Res::string::play())).assert_exists();
        assert!(rule.on_all_nodes_with_text("Yol").is_empty());
    });
}

#[test]
fn delete_asks_then_trashes_and_goes_back() {
    on_the_ui_thread(|| {
        setup(vec![("Yol.m3u8", true, LIST)]);
        let rule = KompozTestRule::new(tini::App);
        open_page_menu(&rule);
        wait_for_text(&rule, &text(Res::string::delete()));
        rule.on_node_with_text(&text(Res::string::delete())).perform_click();
        let ask = text(Res::string::delete_playlist_question()).replace("%1$s", "Yol");
        wait_for_text(&rule, &ask);
        // (cancelling leaves the file)
        rule.on_node_with_text(&text(Res::string::cancel())).perform_click();
        wait_for(&rule, "the question gone", || rule.on_all_nodes_with_text(&ask).is_empty());
        assert!(files().lock().unwrap().trashed.is_empty());
        rule.on_node_with_tag("playlist_menu").perform_click();
        wait_for_text(&rule, &text(Res::string::delete()));
        rule.on_node_with_text(&text(Res::string::delete())).perform_click();
        wait_for_text(&rule, &ask);
        rule.on_node_with_text(&text(Res::string::delete())).perform_click();
        wait_for(&rule, "the file trashed", || files().lock().unwrap().trashed.len() == 1);
        assert_eq!(files().lock().unwrap().trashed, vec![id("Yol.m3u8")]);
        // (back at the tabs)
        wait_for_text(&rule, "Sia");
        assert!(rule.on_all_nodes_with_tag("playlist_menu").is_empty());
    });
}

#[test]
fn a_list_gone_under_its_page_goes_back_to_the_tabs() {
    on_the_ui_thread(|| {
        setup(vec![("Yol.m3u8", true, LIST)]);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Sia");
        push(Screen::Playlist(id("Yol.m3u8")));
        wait_for(&rule, "the page", || !rule.on_all_nodes_with_tag("playlist_menu").is_empty());
        files().lock().unwrap().files.clear();
        playlists::reload();
        wait_for(&rule, "the page gone", || rule.on_all_nodes_with_tag("playlist_menu").is_empty());
        wait_for_text(&rule, "Sia");
    });
}

#[test]
fn the_picker_scrolls_to_the_last_list() {
    on_the_ui_thread(|| {
        let names: Vec<String> = (0..30).map(|i| format!("List{i:02}.m3u8")).collect();
        setup(names.iter().map(|n| (n.as_str(), true, b"#EXTM3U\n" as &[u8])).collect());
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Sia");
        tini::ui::add_to_playlist::open_picker(vec![1]);
        wait_for_text(&rule, &text(Res::string::new_playlist()));
        // (scrolled to: an item past the screen answers its click only when the column scrolls)
        let last = rule.on_node_with_text("List29");
        last.perform_scroll_to();
        last.perform_click();
        wait_for_text(&rule, "Added to List29");
        assert!(file_text("List29.m3u8").contains("../A/1.flac"));
    });
}

static FOUR: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn four_tracks() -> Vec<Track> {
    (10..14)
        .map(|id| Track {
            id,
            uri: format!("content://media/external/audio/media/{id}"),
            path: format!("Music/C/{id}.flac"),
            name: format!("{id}.flac"),
            mime: "audio/flac".into(),
            title: format!("T{id}"),
            album: Some(format!("Alb{id}")),
            album_id: id + 100,
            ..Track::default()
        })
        .collect()
}

/// Four more tracks, each of an album of its own, in the library (the app's start reads them).
fn four_albums() {
    FOUR.store(true, std::sync::atomic::Ordering::SeqCst);
    let mut all = tracks();
    all.extend(four_tracks());
    player().library_reloaded(Arc::new(Library::new(all.clone())));
    tini::library::install_library(Library::new(all));
    playlists::reload();
}

fn open_menu_item(rule: &KompozTestRule, label: &str) {
    rule.on_node_with_tag("playlist_menu").perform_click();
    wait_for_text(rule, label);
    rule.on_node_with_text(label).perform_click();
    rule.wait_for_idle();
}

#[test]
fn tab_row_shows_a_collage() {
    on_the_ui_thread(|| {
        setup(vec![("Yol.m3u8", true, b"#EXTM3U\n../C/10.flac\n../C/11.flac\n../C/12.flac\n../C/13.flac\n")]);
        four_albums();
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Sia");
        named_args!(rule.on_node(has_content_description(&text(Res::string::tab_playlists()), false, false)))
            .perform_click();
        wait_for_text(&rule, "Yol");
        wait_for(&rule, "4 covers", || {
            named_args!(rule.on_all_nodes_with_tag("playlist_cover_cell", use_unmerged_tree = true)).len() == 4
        });
    });
}

#[test]
fn page_collage_asks_album_page_sizes_and_is_named() {
    on_the_ui_thread(|| {
        setup(vec![("Yol.m3u8", true, b"#EXTM3U\n../C/10.flac\n../C/11.flac\n../C/12.flac\n../C/13.flac\n")]);
        four_albums();
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Sia");
        push(Screen::Playlist(id("Yol.m3u8")));
        wait_for_text(&rule, &text(Res::string::play()));
        wait_for(&rule, "4 covers", || {
            named_args!(rule.on_all_nodes_with_tag("playlist_cover_cell", use_unmerged_tree = true)).len() == 4
        });
        // (the cells ask the album page's size, which they show without upscaling, as the lines ask the rows'; no
        // size of their own)
        let big = |s: &Vec<u32>| s.iter().filter(|&&x| x == tini::ui::lists::BIG_COVER_PX).count();
        wait_for(&rule, "the cells' covers asked", || big(&files().lock().unwrap().cover_sizes) >= 4);
        let sizes = files().lock().unwrap().cover_sizes.clone();
        assert!(sizes.iter().all(|&s| s == tini::ui::lists::BIG_COVER_PX || s == tini::ui::lists::ROW_COVER_PX), "{sizes:?}");
        // (TalkBack names the header's picture by the list)
        named_args!(rule.on_node(has_content_description("Yol", false, false), use_unmerged_tree = true)).assert_exists();
    });
}

#[test]
fn page_header_shows_the_chosen_picture() {
    on_the_ui_thread(|| {
        setup(vec![("Yol.m3u8", true, b"#EXTM3U\n#EXTIMG:../../Pictures/Tini/Yol.jpg\n../A/1.flac\n")]);
        files().lock().unwrap().pictures.push(("Pictures/Tini/Yol.jpg".into(), b"pic".to_vec()));
        playlists::reload();
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Sia");
        push(Screen::Playlist(id("Yol.m3u8")));
        wait_for_text(&rule, &text(Res::string::play()));
        named_args!(rule.on_node_with_tag("playlist_cover_picture", use_unmerged_tree = true)).assert_exists();
    });
}

#[test]
fn menu_choose_cover_asks_the_platform() {
    on_the_ui_thread(|| {
        setup(vec![("Yol.m3u8", true, b"#EXTM3U\n../A/1.flac\n")]);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Sia");
        push(Screen::Playlist(id("Yol.m3u8")));
        wait_for_text(&rule, &text(Res::string::play()));
        open_menu_item(&rule, &text(Res::string::choose_cover()));
        assert_eq!(files().lock().unwrap().picks, 1);
    });
}

#[test]
fn menu_remove_cover() {
    on_the_ui_thread(|| {
        setup(vec![
            ("Yol.m3u8", true, b"#EXTM3U\n#EXTIMG:../../Pictures/Tini/Yol.jpg\n../A/1.flac\n"),
            ("Ev.m3u8", true, b"#EXTM3U\n../A/1.flac\n"),
        ]);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Sia");
        // (a list with no picture line has no Remove cover)
        push(Screen::Playlist(id("Ev.m3u8")));
        wait_for_text(&rule, &text(Res::string::play()));
        rule.on_node_with_tag("playlist_menu").perform_click();
        wait_for_text(&rule, &text(Res::string::choose_cover()));
        assert!(rule.on_all_nodes_with_text(&text(Res::string::remove_cover())).is_empty());
        pop();
        push(Screen::Playlist(id("Yol.m3u8")));
        wait_for_text(&rule, &text(Res::string::play()));
        open_menu_item(&rule, &text(Res::string::remove_cover()));
        wait_for(&rule, "the line gone", || !file_text("Yol.m3u8").contains("#EXTIMG"));
    });
}

/// Whether a blur of what is behind (frosted glass) was drawn within the bounds of the node tagged "glass".
fn glass_drawn(rule: &KompozTestRule) -> bool {
    let glass = rule.on_node_with_tag(tini::ui::glass::GLASS_TAG).get_bounds_in_root();
    let canvas = rule.draw();
    canvas.backdrops.iter().any(|b| {
        b.bounds.left >= glass.left - 1.0 && b.bounds.top >= glass.top - 1.0 && b.bounds.right <= glass.right + 1.0 && b.bounds.bottom <= glass.bottom + 1.0 && b.bounds.width() > 0.0
    })
}

#[test]
fn a_menu_is_drawn_as_frosted_glass() {
    on_the_ui_thread(|| {
        setup(vec![("Yol.m3u8", true, LIST)]);
        let rule = KompozTestRule::new(tini::App);
        open_page_menu(&rule);
        wait_for_text(&rule, &text(Res::string::rename()));
        assert!(glass_drawn(&rule));
    });
}

#[test]
fn a_dialog_is_drawn_as_frosted_glass() {
    on_the_ui_thread(|| {
        setup(vec![("Yol.m3u8", true, LIST)]);
        let rule = KompozTestRule::new(tini::App);
        open_page_menu(&rule);
        wait_for_text(&rule, &text(Res::string::rename()));
        rule.on_node_with_text(&text(Res::string::rename())).perform_click();
        wait_for(&rule, "the name field", || !rule.on_all_nodes_with_tag("playlist_name").is_empty());
        assert_eq!(rule.on_all_nodes_with_tag(tini::ui::glass::GLASS_TAG).len(), 1, "only the dialog's glass is up");
        assert!(glass_drawn(&rule));
    });
}
