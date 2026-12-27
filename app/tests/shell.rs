//! The shell and the library's lists: tabs, an album's page, greyed rows, back, the rail of a wide window. A fake
//! bridge gives a library of 12 tracks (3 albums, one ALAC file); a fake backend records what the player opens. Its
//! own process: the tests run one after the other on one UI thread (KompozR's), where the installed player lives.

use kompoz::named_args;
use kompoz::resources::{
    DensityQualifier, LanguageQualifier, RegionQualifier, ResourceEnvironment, StringResource, ThemeQualifier,
    get_string_in, run_blocking,
};
use kompoz::test::{KompozTestRule, has_content_description, has_role, has_text, on_the_ui_thread};
use kompoz::ui::semantics::Role;
use kompoz::prelude::IntSize;
use kompoz::test::SemanticsNodeInteraction;
use kompoz::ui::input::PointerType;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};
use tini::Res;
use tini::platform::{Bridge, Permission, install_bridge};
use tini::player::{Backend, BackendState, Player, install_player};
use tini_library::{Library, Track};

struct FakeBridge {
    dir: PathBuf,
}

/// The library the fake gives in place of [`tracks`] (a test's own), none: those.
static GIVEN: Mutex<Option<Vec<Track>>> = Mutex::new(None);

impl Bridge for FakeBridge {
    fn query_audio(&self) -> Vec<Track> {
        GIVEN.lock().unwrap().clone().unwrap_or_else(tracks)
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
}

fn dir() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("tini-shell-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        install_bridge(Box::leak(Box::new(FakeBridge { dir: dir.clone() })));
        dir
    })
}

fn uri(id: i64) -> String {
    format!("content://media/external/audio/media/{id}")
}

/// Three albums of four tracks; album 101's track numbers run backwards (its first track is id 4); id 12 is ALAC.
fn tracks() -> Vec<Track> {
    let albums = [(101, "First Light", "Ayla", "Folder One"), (102, "Second Wind", "Ayla", "Folder One"), (103, "Third Coast", "Berk", "Folder Two")];
    let mut out = Vec::new();
    for (a, (album_id, album, artist, folder)) in albums.into_iter().enumerate() {
        for n in 0..4 {
            let id = (a * 4 + n + 1) as i64;
            let alac = id == 12;
            let name = if alac { format!("{id}.m4a") } else { format!("{id}.flac") };
            out.push(Track {
                id,
                uri: uri(id),
                path: format!("/storage/emulated/0/Music/{folder}/{name}"),
                mime: if alac { "audio/alac".into() } else { "audio/flac".into() },
                title: if alac { "Aaa Lossless".into() } else { format!("Song {id}") },
                artist: Some(artist.into()),
                album: Some(album.into()),
                album_id,
                track: if album_id == 101 { 4 - n as u32 } else { n as u32 + 1 },
                duration_ms: 180_000,
                name,
                ..Track::default()
            });
        }
    }
    out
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

/// A fresh player on a fake backend, knowing the library, installed on this thread; the shell back at its tabs.
fn setup() -> Fake {
    let root = dir().join(format!("player-{}", COUNT.with(|c| c.replace(c.get() + 1))));
    let fake = Fake::default();
    let p = Player::with_backend(Box::new(fake.clone()), root.join("data"), root.join("cache"));
    p.library_reloaded(Arc::new(Library::new(tracks())));
    install_player(p);
    while tini::ui::shell::pop() {}
    tini::ui::shell::set_tab(tini::ui::shell::Tab::Artists);
    // (the desktop's: no added folders, the pill at every width)
    *GIVEN.lock().unwrap() = None;
    tini::settings::change(|s| s.folders.clear());
    tini::ui::shell::set_rail_when_wide(false);
    tini::library::reload();
    fake
}

thread_local! {
    static COUNT: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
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

/// Waits (the clock advancing: the library is read on a worker) until `t` shows.
fn wait_for_text(rule: &KompozTestRule, t: &str) {
    let t2 = t.to_string();
    named_args!(rule.wait_until(
        condition_description = Some(t),
        timeout_millis = 5_000,
        condition = || !rule.on_all_nodes_with_text(&t2).is_empty()
    ));
}

/// Clicks a tab: the pill's icon (its description), or the rail's item (its label, a tab to accessibility).
fn open_tab(rule: &KompozTestRule, name: StringResource) {
    let name = text(name);
    let matcher = has_content_description(&name, false, false).or(has_text(&name, false, false).and(has_role(Role::Tab)));
    named_args!(rule.on_node(matcher)).perform_click();
}

/// A finger held on `node` for 600 ms, then lifted (a long press).
fn long_press(rule: &KompozTestRule, node: SemanticsNodeInteraction<'_>) {
    let at = node.get_unclipped_bounds_in_root().center();
    rule.host().pointer_down(at, -1, 0, PointerType::Touch);
    rule.advance_time_by(600);
    rule.host().pointer_up(at, -1, 0);
    rule.host().pointer_exit();
    rule.advance_frame();
}

#[test]
fn a_pill_tab_tells_its_name_in_a_tooltip_and_a_rail_tab_has_none() {
    on_the_ui_thread(|| {
        setup();
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Ayla");
        let albums = text(Res::string::tab_albums());
        // (counted: the albums' page, kept beside this one, says its name too)
        let before = rule.on_all_nodes_with_text(&albums).len();
        long_press(&rule, rule.on_node_with_content_description(&albums));
        assert_eq!(rule.on_all_nodes_with_text(&albums).len(), before + 1, "the tooltip");
        // (gone by itself)
        rule.advance_time_by(1600);
        rule.wait_for_idle();
        assert_eq!(rule.on_all_nodes_with_text(&albums).len(), before);
        drop(rule);

        // The rail's tabs say their names under their icons: no tooltip.
        tini::ui::shell::set_rail_when_wide(true);
        let wide = KompozTestRule::with_viewport(tini::App, IntSize::new(1_000, 800));
        wait_for_text(&wide, "Ayla");
        // (on its tab first: the press would open it, and its page say its name)
        open_tab(&wide, Res::string::tab_albums());
        wait_for_text(&wide, "First Light");
        let before = wide.on_all_nodes_with_text(&albums).len();
        let matcher = has_text(&albums, false, false).and(has_role(Role::Tab));
        long_press(&wide, named_args!(wide.on_node(matcher)));
        assert_eq!(wide.on_all_nodes_with_text(&albums).len(), before);
    });
}

#[test]
fn tabs_switch_lists() {
    on_the_ui_thread(|| {
        setup();
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Ayla");
        rule.on_node_with_text("Berk").assert_exists();

        open_tab(&rule, Res::string::tab_albums());
        wait_for_text(&rule, "First Light");
        // (the artists' rows gone: the one "Berk" is an album's cell)
        rule.on_node_with_text("Berk").assert_text_contains("Third Coast");

        open_tab(&rule, Res::string::tab_tracks());
        wait_for_text(&rule, "Aaa Lossless");
        rule.on_node_with_text("First Light").assert_does_not_exist();

        open_tab(&rule, Res::string::tab_folders());
        wait_for_text(&rule, "Folder One");
        rule.on_node_with_text("Folder Two").assert_exists();
        rule.on_node_with_text("Aaa Lossless").assert_does_not_exist();
    });
}

#[test]
fn album_opens_detail_and_play_starts_first_track() {
    on_the_ui_thread(|| {
        let fake = setup();
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Ayla");
        open_tab(&rule, Res::string::tab_albums());
        wait_for_text(&rule, "First Light");
        rule.on_node_with_text("First Light").perform_click();
        let play = text(Res::string::play());
        wait_for_text(&rule, &play);
        assert_eq!(tini::ui::shell::top(), tini::ui::shell::Screen::Album(101));
        // (the album's tracks, in track-number order: id 4 first)
        rule.on_node_with_text("Song 4").assert_exists();
        rule.on_node_with_text(&play).perform_click();
        rule.wait_for_idle();
        assert_eq!(fake.0.borrow().opens, vec![uri(4)]);
    });
}

#[test]
fn unsupported_row_is_greyed_and_does_not_play() {
    on_the_ui_thread(|| {
        let fake = setup();
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Ayla");
        open_tab(&rule, Res::string::tab_tracks());
        wait_for_text(&rule, "Aaa Lossless");
        // The row says why (its label), and is greyed.
        let label = text(Res::string::not_supported_yet()).replace("%1$s", "ALAC");
        rule.on_all_nodes_with_text(&label).assert_count_equals(1);
        rule.on_node_with_tag("unsupported").assert_exists();
        rule.on_node_with_text("Aaa Lossless").perform_click();
        // A snackbar says it too; nothing plays.
        named_args!(rule.wait_until(
            condition_description = Some("the snackbar"),
            timeout_millis = 5_000,
            condition = || rule.on_all_nodes_with_text(&label).len() == 2
        ));
        assert!(fake.0.borrow().opens.is_empty());
        // A playable row plays.
        rule.on_node_with_text("Song 1").perform_click();
        rule.wait_for_idle();
        assert_eq!(fake.0.borrow().opens, vec![uri(1)]);
    });
}

#[test]
fn back_pops_detail() {
    on_the_ui_thread(|| {
        setup();
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Ayla");
        rule.on_node_with_text("Ayla").perform_click();
        let shuffle = text(Res::string::shuffle());
        wait_for_text(&rule, &shuffle);
        assert_eq!(tini::ui::shell::top(), tini::ui::shell::Screen::Artist(Some("Ayla".into())));
        rule.on_node_with_content_description(&text(Res::string::back())).perform_click();
        rule.wait_for_idle();
        assert_eq!(tini::ui::shell::top(), tini::ui::shell::Screen::Tabs);
        rule.on_node_with_text(&shuffle).assert_does_not_exist();
        rule.on_node_with_text("Berk").assert_exists();
        // With nothing pushed, there is nothing to pop.
        assert!(!tini::ui::shell::pop());
    });
}

#[test]
fn wide_window_shows_rail() {
    on_the_ui_thread(|| {
        setup();
        // (Android's: its rail on a wide screen)
        tini::ui::shell::set_rail_when_wide(true);
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Ayla");
        rule.on_node_with_tag("tab_pill").assert_exists();
        rule.on_node_with_tag("rail").assert_does_not_exist();
        drop(rule);

        let wide = KompozTestRule::with_viewport(tini::App, IntSize::new(1_000, 800));
        wait_for_text(&wide, "Ayla");
        wide.on_node_with_tag("rail").assert_exists();
        wide.on_node_with_tag("tab_pill").assert_does_not_exist();
        // The rail's tabs work as the pill's.
        open_tab(&wide, Res::string::tab_albums());
        wait_for_text(&wide, "First Light");
    });
}

#[test]
fn desktop_keeps_the_pill_when_wide() {
    on_the_ui_thread(|| {
        setup();
        let wide = KompozTestRule::with_viewport(tini::App, IntSize::new(1_100, 760));
        wait_for_text(&wide, "Ayla");
        wide.on_node_with_tag("tab_pill").assert_exists();
        wide.on_node_with_tag("rail").assert_does_not_exist();
        open_tab(&wide, Res::string::tab_albums());
        wait_for_text(&wide, "First Light");
    });
}

/// A track of the desktop's: `folder` its folder's library path (absolute, without the leading `/`).
fn desktop_track(id: i64, folder: &str, title: &str) -> Track {
    Track {
        id,
        uri: uri(id),
        path: format!("{folder}/{id}.flac"),
        name: format!("{id}.flac"),
        mime: "audio/flac".into(),
        title: title.into(),
        artist: Some("Deniz".into()),
        album: Some("Kıyı".into()),
        album_id: 301,
        duration_ms: 180_000,
        ..Track::default()
    }
}

#[test]
fn folders_tab_starts_at_added_folders() {
    on_the_ui_thread(|| {
        setup();
        let base = dir().join("roots");
        let (muzik, diger) = (base.join("x/Müzik"), base.join("y/Diğer"));
        std::fs::create_dir_all(muzik.join("Caz")).unwrap();
        std::fs::create_dir_all(&diger).unwrap();
        let lib = |p: &Path| std::fs::canonicalize(p).unwrap().to_str().unwrap().trim_start_matches('/').to_string();
        *GIVEN.lock().unwrap() = Some(vec![
            desktop_track(21, &lib(&muzik), "Blue"),
            desktop_track(22, &lib(&diger), "Green"),
            desktop_track(23, &lib(&muzik.join("Caz")), "Bright"),
        ]);
        tini::settings::change(|s| s.folders = vec![muzik.clone(), diger.clone()]);
        tini::library::reload();
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Deniz");
        open_tab(&rule, Res::string::tab_folders());
        // The added folders by their own names, in the settings' order; not the disk's top folders.
        wait_for_text(&rule, "Müzik");
        rule.on_node_with_text("Diğer").assert_exists();
        let tmp = base.components().nth(1).unwrap().as_os_str().to_str().unwrap().to_string();
        rule.on_node_with_text(&tmp).assert_does_not_exist();
        rule.on_node_with_text("Caz").assert_does_not_exist();
        let (first, second) = (rule.on_node_with_text("Müzik").get_bounds_in_root(), rule.on_node_with_text("Diğer").get_bounds_in_root());
        assert!(first.top < second.top, "Müzik first");
        // Opened: its sub-folder and its own track.
        rule.on_node_with_text("Müzik").perform_click();
        wait_for_text(&rule, "Caz");
        rule.on_node_with_text("Blue").assert_exists();
        rule.on_node_with_text("Green").assert_does_not_exist();
        rule.on_node_with_text("Bright").assert_does_not_exist();
        // Down into the sub-folder, and back.
        rule.on_node_with_text("Caz").perform_click();
        wait_for_text(&rule, "Bright");
        rule.on_node_with_text("Blue").assert_does_not_exist();
        rule.on_node_with_content_description(&text(Res::string::back())).perform_click();
        wait_for_text(&rule, "Blue");
        rule.on_node_with_text("Caz").assert_exists();
    });
}

#[test]
fn a_folder_of_folders_plays_everything_under_it() {
    on_the_ui_thread(|| {
        let fake = setup();
        let root = dir().join("roots2/Kök");
        std::fs::create_dir_all(root.join("Alt/Derin")).unwrap();
        let lib = |p: &Path| std::fs::canonicalize(p).unwrap().to_str().unwrap().trim_start_matches('/').to_string();
        *GIVEN.lock().unwrap() = Some(vec![
            desktop_track(32, &lib(&root.join("Alt/Derin")), "Deeper"),
            desktop_track(31, &lib(&root.join("Alt")), "Deep"),
        ]);
        tini::settings::change(|s| s.folders = vec![root.clone()]);
        tini::library::reload();
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Deniz");
        // (an earlier test's library may show "Deniz" already: this one's read done first)
        named_args!(rule.wait_until(
            condition_description = Some("the library read"),
            timeout_millis = 5_000,
            condition = || !tini::library::reading()
        ));
        open_tab(&rule, Res::string::tab_folders());
        wait_for_text(&rule, "Kök");
        // The row and the page agree: two tracks under it.
        rule.on_node_with_text("Kök").assert_text_contains("2 tracks");
        rule.on_node_with_text("Kök").perform_click();
        wait_for_text(&rule, "Alt");
        let page = format!("/{} · 2 tracks", lib(&root));
        rule.on_node_with_text(&page).assert_exists();
        // Play: everything under it, in the folders' order.
        rule.on_node_with_text(&text(Res::string::play())).perform_click();
        rule.wait_for_idle();
        assert_eq!(fake.0.borrow().opens, vec![uri(31)]);
        assert_eq!(tini::player::player().queue_ids(), vec![31, 32]);
    });
}

#[test]
fn snackbar_shows_once() {
    on_the_ui_thread(|| {
        setup();
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Ayla");
        // (a message from the player's side: a track skipped)
        let coming = text(Res::string::skipped_unplayable()).replace("%1$s", "Song 9");
        tini::ui::shell::notify(tini::ui::shell::Message::Skipped("Song 9".into()));
        wait_for_text(&rule, &coming);
        // Gone in its time...
        rule.advance_time_by(10_000);
        rule.wait_for_idle();
        rule.on_node_with_text(&coming).assert_does_not_exist();
        // ...and not shown again when the shell is made again (another page, back; or a new activity).
        rule.on_node_with_text("Ayla").perform_click();
        rule.wait_for_idle();
        rule.on_node_with_content_description(&text(Res::string::back())).perform_click();
        rule.wait_for_idle();
        rule.on_node_with_text(&coming).assert_does_not_exist();
        drop(rule);
        let again = KompozTestRule::new(tini::App);
        wait_for_text(&again, "Ayla");
        again.advance_time_by(500);
        again.on_node_with_text(&coming).assert_does_not_exist();
    });
}

#[test]
fn artists_header_counts_artists() {
    on_the_ui_thread(|| {
        setup();
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Ayla");
        rule.on_node_with_text("2 artists · 12 tracks").assert_exists();
    });
}

#[test]
fn the_ground_is_the_night_image_for_a_dark_theme_and_the_day_one_for_a_light() {
    use tini::settings::Theme;
    on_the_ui_thread(|| {
        setup();
        tini::ui::shell::set_image_ground(true);
        tini::settings::change(|s| {
            s.theme = Theme::Dark;
            s.system_colors = false;
        });
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Ayla");
        rule.on_node_with_tag("ground_night").assert_exists();
        rule.on_node_with_tag("ground_veil").assert_exists();
        rule.on_all_nodes_with_tag("ground_day").assert_count_equals(0);
        // (the image is drawn, the whole screen's size)
        let canvas = rule.draw();
        assert!(!canvas.drawn_images.is_empty(), "no image drawn");

        tini::settings::change(|s| s.theme = Theme::Light);
        rule.wait_for_idle();
        rule.on_node_with_tag("ground_day").assert_exists();
        rule.on_all_nodes_with_tag("ground_night").assert_count_equals(0);

        // The desktop's: no image, the painted ground stays.
        tini::ui::shell::set_image_ground(false);
        rule.wait_for_idle();
        tini::settings::change(|s| s.theme = Theme::Dark);
        rule.wait_for_idle();
        rule.on_all_nodes_with_tag("ground_night").assert_count_equals(0);
        rule.on_all_nodes_with_tag("ground_veil").assert_count_equals(0);
    });
}

#[test]
fn a_dark_background_picks_night_and_a_light_one_day() {
    use kompoz::prelude::*;
    assert!(tini::ui::shell::ground_is_night(dark_color_scheme().background));
    assert!(!tini::ui::shell::ground_is_night(light_color_scheme().background));
}
