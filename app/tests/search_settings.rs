//! Search and settings: the results grouped (artists, albums, tracks; an empty group hidden), a Turkish query, a
//! result tapped as in the lists; the theme kept across a reload of the settings; every English string in Turkish.
//! A fake bridge gives a small library (one ALAC file); a fake backend records what the player opens. Its own
//! process: the tests run one after the other on one UI thread (KompozR's), where the installed player lives.

use kompoz::named_args;
use kompoz::resources::{
    DensityQualifier, LanguageQualifier, RegionQualifier, ResourceEnvironment, StringResource, ThemeQualifier,
    get_string_in, run_blocking,
};
use kompoz::test::{KompozTestRule, on_the_ui_thread};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use tini::Res;
use tini::platform::{Bridge, Permission, install_bridge};
use tini::player::{Backend, BackendState, Player, install_player};
use tini::settings::{Language, Theme};
use tini_library::{Library, Track};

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
}

fn dir() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("tini-search-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        install_bridge(Box::leak(Box::new(FakeBridge { dir: dir.clone() })));
        dir
    })
}

fn uri(id: i64) -> String {
    format!("content://media/external/audio/media/{id}")
}

/// Two artists, two albums; id 4 is ALAC.
fn tracks() -> Vec<Track> {
    let rows = [
        (1, "Ilık Rüzgar", "Sezen Aksu", "Gülümse", 201),
        (2, "Kaybolan Yıllar", "Sezen Aksu", "Gülümse", 201),
        (3, "Deniz Feneri", "Berk", "Kıyı", 202),
        (4, "Rüzgar Lossless", "Berk", "Kıyı", 202),
    ];
    rows.into_iter()
        .map(|(id, title, artist, album, album_id)| {
            let alac = id == 4;
            let name = if alac { format!("{id}.m4a") } else { format!("{id}.flac") };
            Track {
                id,
                uri: uri(id),
                path: format!("/storage/emulated/0/Music/{name}"),
                mime: if alac { "audio/alac".into() } else { "audio/flac".into() },
                title: title.into(),
                artist: Some(artist.into()),
                album: Some(album.into()),
                album_id,
                track: id as u32,
                duration_ms: 180_000,
                name,
                ..Track::default()
            }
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

/// A fresh player on a fake backend, knowing the library, installed on this thread; the shell back at its tabs.
fn setup() -> Fake {
    let root = dir().join(format!("player-{}", COUNT.with(|c| c.replace(c.get() + 1))));
    let fake = Fake::default();
    let p = Player::with_backend(Box::new(fake.clone()), root.join("data"), root.join("cache"));
    p.library_reloaded(Arc::new(Library::new(tracks())));
    install_player(p);
    tini::library::skip_restore();
    while tini::ui::shell::pop() {}
    tini::ui::shell::set_tab(tini::ui::shell::Tab::Artists);
    fake
}

/// The string as the test host shows it (in English, whatever the machine's language).
fn text(r: StringResource) -> String {
    text_in("en", r)
}

/// The string in `language`.
fn text_in(language: &str, r: StringResource) -> String {
    let environment = ResourceEnvironment::new(
        LanguageQualifier::new(language),
        RegionQualifier::new(""),
        ThemeQualifier::select_by_value(false),
        DensityQualifier::Mdpi,
    );
    run_blocking(get_string_in(&environment, &r)).unwrap()
}

/// Waits (the clock advancing: the library is read, and searched, on a worker) until `t` shows.
fn wait_for_text(rule: &KompozTestRule, t: &str) {
    let t2 = t.to_string();
    named_args!(rule.wait_until(
        condition_description = Some(t),
        timeout_millis = 5_000,
        condition = || !rule.on_all_nodes_with_text(&t2).is_empty()
    ));
}

/// Waits until the node tagged `tag` shows.
fn wait_for_tag(rule: &KompozTestRule, tag: &str) {
    let t = tag.to_string();
    named_args!(rule.wait_until(
        condition_description = Some(tag),
        timeout_millis = 5_000,
        condition = || !rule.on_all_nodes_with_tag(&t).is_empty()
    ));
}

/// The app at its tabs, the library read, then the search screen opened from the top's button.
fn open_search() -> KompozTestRule {
    let rule = KompozTestRule::new(tini::App);
    wait_for_text(&rule, "Sezen Aksu");
    rule.on_node_with_content_description(&text(Res::string::search())).perform_click();
    rule.wait_for_idle();
    assert_eq!(tini::ui::shell::top(), tini::ui::shell::Screen::Search);
    rule
}

/// Types `q` in place of the query.
fn search(rule: &KompozTestRule, q: &str) {
    rule.on_node_with_tag("search_field").perform_text_replacement(q);
}

#[test]
fn search_shows_grouped_results() {
    on_the_ui_thread(|| {
        setup();
        let rule = open_search();
        search(&rule, "sezen");
        wait_for_tag(&rule, "search_tracks");
        // The artist, her album and her tracks, each under its heading.
        rule.on_node_with_tag("search_artists").assert_exists();
        rule.on_node_with_tag("search_albums").assert_exists();
        rule.on_node_with_text("Gülümse").assert_exists();
        rule.on_node_with_text("Ilık Rüzgar").assert_exists();
        rule.on_node_with_text("Kaybolan Yıllar").assert_exists();
        rule.on_node_with_text("Deniz Feneri").assert_does_not_exist();

        // Only tracks match: the other headings are gone.
        search(&rule, "kaybolan");
        named_args!(rule.wait_until(
            condition_description = Some("the artists' heading gone"),
            timeout_millis = 5_000,
            condition = || rule.on_all_nodes_with_tag("search_artists").is_empty()
        ));
        rule.on_node_with_tag("search_albums").assert_does_not_exist();
        rule.on_node_with_tag("search_tracks").assert_exists();
        rule.on_node_with_text("Kaybolan Yıllar").assert_exists();
        rule.on_node_with_text("Ilık Rüzgar").assert_does_not_exist();

        // Nothing matches: no headings, and it says so.
        search(&rule, "zzzz");
        wait_for_text(&rule, &text(Res::string::search_nothing()));
        rule.on_node_with_tag("search_tracks").assert_does_not_exist();
    });
}

#[test]
fn search_turkish_query() {
    on_the_ui_thread(|| {
        setup();
        let rule = open_search();
        search(&rule, "ılık");
        wait_for_text(&rule, "Ilık Rüzgar");
        rule.on_node_with_text("Kaybolan Yıllar").assert_does_not_exist();
        // (capitals too: I is ı)
        search(&rule, "KIYI");
        wait_for_text(&rule, "Kıyı");
    });
}

#[test]
fn search_results_tap_like_the_lists() {
    on_the_ui_thread(|| {
        let fake = setup();
        let rule = open_search();
        search(&rule, "rüzgar");
        wait_for_text(&rule, "Rüzgar Lossless");
        // The ALAC file: greyed, says why, doesn't play.
        rule.on_node_with_tag("unsupported").assert_exists();
        let label = text(Res::string::not_supported_yet()).replace("%1$s", "ALAC");
        rule.on_node_with_text("Rüzgar Lossless").perform_click();
        named_args!(rule.wait_until(
            condition_description = Some("the snackbar"),
            timeout_millis = 5_000,
            condition = || rule.on_all_nodes_with_text(&label).len() == 2
        ));
        assert!(fake.0.borrow().opens.is_empty());
        // A playable one plays.
        rule.on_node_with_text("Ilık Rüzgar").perform_click();
        rule.wait_for_idle();
        assert_eq!(fake.0.borrow().opens, vec![uri(1)]);
        // An artist opens her page.
        search(&rule, "berk");
        wait_for_tag(&rule, "search_artists");
        rule.on_node_with_text("Berk").perform_click();
        rule.wait_for_idle();
        assert_eq!(tini::ui::shell::top(), tini::ui::shell::Screen::Artist(Some("Berk".into())));
        // Back: the search as it was.
        rule.on_node_with_content_description(&text(Res::string::back())).perform_click();
        wait_for_tag(&rule, "search_artists");
        assert_eq!(tini::ui::shell::top(), tini::ui::shell::Screen::Search);
    });
}

#[test]
fn theme_setting_persists() {
    on_the_ui_thread(|| {
        setup();
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Sezen Aksu");
        rule.on_node_with_content_description(&text(Res::string::settings())).perform_click();
        wait_for_text(&rule, &text(Res::string::settings_theme_dark()));
        rule.on_node_with_text(&text(Res::string::settings_theme_dark())).perform_click();
        rule.wait_for_idle();
        assert_eq!(tini::settings::get().theme, Theme::Dark);
        // Kept: read again from its file, still dark.
        tini::settings::reload();
        assert_eq!(tini::settings::get().theme, Theme::Dark);
        let file = std::fs::read_to_string(dir().join("data").join("settings.txt")).unwrap();
        assert!(file.contains("theme=dark"), "{file}");
        // The page shows the version on the updates' card, its button and its switch, and where the source is.
        let version = text(Res::string::update_version()).replace("%1$s", env!("CARGO_PKG_VERSION"));
        rule.on_node_with_text(&version).assert_exists();
        rule.on_node_with_text(&text(Res::string::update_check())).assert_exists();
        rule.on_node_with_text(&text(Res::string::update_auto())).assert_exists();
        rule.on_node_with_text(&text(Res::string::source_url())).assert_exists();
        // Light again, the same way.
        rule.on_node_with_text(&text(Res::string::settings_theme_light())).perform_click();
        rule.wait_for_idle();
        tini::settings::reload();
        assert_eq!(tini::settings::get().theme, Theme::Light);
    });
}

#[test]
fn spectrum_bar_switch_in_settings() {
    on_the_ui_thread(|| {
        setup();
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Sezen Aksu");
        rule.on_node_with_content_description(&text(Res::string::settings())).perform_click();
        wait_for_text(&rule, &text(Res::string::settings_spectrum_bar()));
        assert!(!tini::settings::get().spectrum_bar, "off at first");
        rule.on_node_with_text(&text(Res::string::settings_spectrum_bar())).perform_click();
        rule.wait_for_idle();
        assert!(tini::settings::get().spectrum_bar);
        assert_eq!(text_in("en", Res::string::settings_spectrum_bar()), "Show the Tını progress bar");
        assert_eq!(text_in("tr", Res::string::settings_spectrum_bar()), "Tını ilerleme çubuğunu göster");
    });
}

#[test]
fn language_setting_overrides_the_systems() {
    on_the_ui_thread(|| {
        setup();
        tini::settings::change(|s| s.language = Language::System);
        let rule = KompozTestRule::new(tini::App);
        // A Turkish system: the app in Turkish.
        rule.host().set_strings(kompoz::ui::strings::Strings::for_language("tr"));
        wait_for_text(&rule, "Sezen Aksu");
        rule.on_node_with_content_description(&text_in("tr", Res::string::settings())).perform_click();
        wait_for_text(&rule, &text_in("tr", Res::string::language()));
        rule.on_node_with_text(&text_in("tr", Res::string::settings_theme_dark())).assert_exists();
        rule.on_node_with_text(&text_in("tr", Res::string::language_system())).assert_exists();
        // English chosen: English at once, kept.
        rule.on_node_with_text("English").perform_scroll_to().perform_click();
        wait_for_text(&rule, &text(Res::string::language()));
        rule.on_node_with_text(&text(Res::string::settings_theme_dark())).assert_exists();
        rule.on_node_with_text(&text_in("tr", Res::string::settings_theme_dark())).assert_does_not_exist();
        // (the chips name their languages in their own, whatever the UI's)
        rule.on_node_with_text("Türkçe").assert_exists();
        assert_eq!(tini::settings::get().language, Language::English);
        tini::settings::reload();
        assert_eq!(tini::settings::get().language, Language::English);
        let file = std::fs::read_to_string(dir().join("data").join("settings.txt")).unwrap();
        assert!(file.contains("language=en"), "{file}");
        // The system's again: Turkish again.
        rule.on_node_with_text(&text(Res::string::language_system())).perform_scroll_to().perform_click();
        wait_for_text(&rule, &text_in("tr", Res::string::language()));
        rule.on_node_with_text(&text_in("tr", Res::string::settings_theme_dark())).assert_exists();
        assert_eq!(tini::settings::get().language, Language::System);
    });
}

#[test]
fn language_chips_beside_the_title_in_a_wide_window() {
    on_the_ui_thread(|| {
        setup();
        let rule = KompozTestRule::with_viewport(tini::App, kompoz::prelude::IntSize::new(1000, 800));
        wait_for_text(&rule, "Sezen Aksu");
        rule.on_node_with_content_description(&text(Res::string::settings())).perform_click();
        wait_for_text(&rule, &text(Res::string::language()));
        let title = rule.on_node_with_text(&text(Res::string::language())).get_unclipped_bounds_in_root();
        let chip = rule.on_node_with_text("English").get_unclipped_bounds_in_root();
        assert!((title.center().y - chip.center().y).abs() < 2.0, "{title:?} {chip:?}");
        assert!(chip.left > title.right, "{title:?} {chip:?}");
    });
}

#[test]
fn controlling_devices_are_listed_and_taken_out() {
    on_the_ui_thread(|| {
        setup();
        tini::settings::change(|s| {
            s.allowed = vec!["dev-allowed".into()];
            s.refused = vec!["dev-refused".into()];
        });
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Sezen Aksu");
        rule.on_node_with_content_description(&text(Res::string::settings())).perform_click();
        wait_for_text(&rule, &text(Res::string::language()));
        // (Konrul unknown here: the devices by their ids)
        rule.on_node_with_text(&text(Res::string::controlling_devices())).perform_scroll_to().assert_exists();
        rule.on_node_with_text("dev-allowed").perform_scroll_to().assert_exists();
        rule.on_node_with_text("dev-refused").perform_scroll_to().assert_exists();
        rule.on_node_with_text(&text(Res::string::refused_device())).assert_exists();
        let removes = rule.on_all_nodes_with_content_description(&text(Res::string::remove_device()));
        assert_eq!(removes.len(), 2);
        removes.get(0).perform_click();
        rule.wait_for_idle();
        assert!(tini::settings::get().allowed.is_empty());
        assert_eq!(tini::settings::get().refused, vec!["dev-refused".to_string()]);
        rule.on_node_with_text("dev-allowed").assert_does_not_exist();
        // (the last one out: the section goes)
        rule.on_node_with_content_description(&text(Res::string::remove_device())).perform_click();
        rule.wait_for_idle();
        assert!(tini::settings::get().refused.is_empty());
        rule.on_node_with_text(&text(Res::string::controlling_devices())).assert_does_not_exist();
    });
}

#[test]
fn a_device_asking_shows_the_question() {
    on_the_ui_thread(|| {
        setup();
        tini::remote::trust::reset();
        let rule = KompozTestRule::new(tini::App);
        wait_for_text(&rule, "Sezen Aksu");
        assert_eq!(tini::remote::trust::decide("dev-q"), tini::remote::trust::Decision::Pending);
        let question = text(Res::string::control_question()).replace("%1$s", "dev-q");
        wait_for_text(&rule, &question);
        rule.on_node_with_text(&text(Res::string::refuse())).assert_exists();
        rule.on_node_with_text(&text(Res::string::allow())).perform_click();
        rule.wait_for_idle();
        assert_eq!(tini::remote::trust::allowed(), vec!["dev-q".to_string()]);
        rule.on_node_with_text(&question).assert_does_not_exist();
        assert_eq!(tini::remote::trust::decide("dev-q"), tini::remote::trust::Decision::Allowed);
        tini::remote::trust::reset();
    });
}

/// The keys of a strings file: each string's name, each plural's name with each of its quantities.
fn keys(xml: &str) -> BTreeSet<String> {
    let attr = |tag: &str, name: &str| -> Option<String> {
        let at = tag.find(&format!("{name}=\""))? + name.len() + 2;
        Some(tag[at..at + tag[at..].find('"')?].to_string())
    };
    let mut out = BTreeSet::new();
    let mut plural: Option<String> = None;
    for piece in xml.split('<').skip(1) {
        let tag = &piece[..piece.find('>').unwrap_or(piece.len())];
        if tag.starts_with("string ") {
            out.insert(attr(tag, "name").expect("a string without a name"));
        } else if tag.starts_with("plurals ") {
            plural = attr(tag, "name");
            out.insert(plural.clone().expect("plurals without a name"));
        } else if tag.starts_with("/plurals") {
            plural = None;
        } else if tag.starts_with("item ") {
            let p = plural.as_deref().expect("an item outside plurals");
            out.insert(format!("{p}/{}", attr(tag, "quantity").expect("an item without a quantity")));
        }
    }
    out
}

#[test]
fn every_string_has_turkish() {
    let res = Path::new(env!("CARGO_MANIFEST_DIR")).join("kompozResources");
    let en = std::fs::read_to_string(res.join("values/strings.xml")).unwrap();
    let tr = std::fs::read_to_string(res.join("values-tr/strings.xml")).unwrap();
    let (en, tr) = (keys(&en), keys(&tr));
    assert!(en.contains("search_nothing") && en.contains("track_count/other"), "the parser missed keys: {en:?}");
    let missing: Vec<_> = en.difference(&tr).collect();
    let extra: Vec<_> = tr.difference(&en).collect();
    assert!(missing.is_empty(), "English strings without Turkish: {missing:?}");
    assert!(extra.is_empty(), "Turkish strings without English: {extra:?}");
}
