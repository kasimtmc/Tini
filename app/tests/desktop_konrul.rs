//! Konrul on the desktop: its local socket in `$XDG_RUNTIME_DIR` (a temporary one of the test's, with a fake Konrul
//! listening: never the user's), one JSON line a request and one an answer; a download's `files.got` told on the
//! connection that asked for it; a download into `<XDG Music>/Tını` adding that folder when none covers it. The
//! desktop's own bridge, in a home of the test's own. Its own process: the tests run one after the other on one UI
//! thread (KompozR's).
#![cfg(target_os = "linux")]

#[macro_use]
#[path = "support/json.rs"]
mod json;

use json::At;
use kompoz::named_args;
use kompoz::prelude::{Json, JsonElement as Value};
use kompoz::resources::{
    DensityQualifier, LanguageQualifier, RegionQualifier, ResourceEnvironment, StringResource, ThemeQualifier,
    get_string_in, run_blocking,
};
use kompoz::test::{KompozTestRule, has_content_description, has_role, has_text, on_the_ui_thread};
use kompoz::ui::semantics::Role;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tini::Res;
use tini::konrul::{KonrulState, read_devices, set_konrul_state};
use tini::platform::desktop::konrul;
use tini::platform::{bridge, install_bridge};
use tini::settings;
use tini::ui::shell::{Tab, pop, set_tab};

/// The test's root folder, removed when the process ends (its tests done, passed or not).
static ROOT: OnceLock<PathBuf> = OnceLock::new();

extern "C" fn remove_root() {
    if let Some(root) = ROOT.get() {
        let _ = std::fs::remove_dir_all(root);
    }
}

/// `root` made the test's root folder, removed when the process ends.
fn remove_at_exit(root: &Path) {
    if ROOT.set(root.to_path_buf()).is_ok() {
        // SAFETY: a plain function of no arguments registered once; it only removes the test's own folder.
        unsafe { libc::atexit(remove_root) };
    }
}

/// The test's home and runtime folder (made once, the environment pointed at them, the desktop's bridge installed).
fn home() -> &'static Path {
    static HOME: OnceLock<PathBuf> = OnceLock::new();
    HOME.get_or_init(|| {
        let root = std::env::temp_dir().join(format!("tini-desktop-konrul-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        remove_at_exit(&root);
        let home = root.join("home");
        std::fs::create_dir_all(home.join(".config")).unwrap();
        std::fs::create_dir_all(root.join("run")).unwrap();
        let home = home.canonicalize().unwrap();
        // SAFETY: set once, before anything of this process reads the environment, on the one UI thread.
        unsafe {
            std::env::set_var("HOME", &home);
            std::env::set_var("XDG_CONFIG_HOME", home.join(".config"));
            std::env::set_var("XDG_DATA_HOME", home.join(".local/share"));
            std::env::set_var("XDG_CACHE_HOME", home.join(".cache"));
            std::env::set_var("XDG_RUNTIME_DIR", root.join("run"));
        }
        install_bridge(tini::platform::desktop::bridge());
        home
    })
}

/// A fresh home: no folders added, no music, no Konrul listening, the default wait.
fn setup() -> &'static Path {
    let home = home();
    settings::change(|s| s.folders.clear());
    let _ = std::fs::remove_dir_all(home.join("Music"));
    let _ = std::fs::remove_file(konrul::socket_path());
    konrul::set_timeout(konrul::TIMEOUT);
    set_konrul_state(KonrulState::Unknown);
    home
}

/// What the fake Konrul does with a request: the lines it writes back (answers and events), maybe none.
type Answer = dyn Fn(&Value) -> Vec<String> + Send + Sync;

/// A fake Konrul on the socket's path; stopped (its connections closed, its socket gone) when dropped.
struct Fake {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

fn fake(answer: impl Fn(&Value) -> Vec<String> + Send + Sync + 'static) -> Fake {
    let path = konrul::socket_path();
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap();
    listener.set_nonblocking(true).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let answer: Arc<Answer> = Arc::new(answer);
    let stopping = stop.clone();
    let thread = std::thread::spawn(move || {
        let mut clients = Vec::new();
        while !stopping.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let (stopping, answer) = (stopping.clone(), answer.clone());
                    clients.push(std::thread::spawn(move || client(stream, &stopping, &*answer)));
                }
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        for c in clients {
            let _ = c.join();
        }
        let _ = std::fs::remove_file(konrul::socket_path());
    });
    Fake { stop, thread: Some(thread) }
}

fn client(stream: UnixStream, stop: &AtomicBool, answer: &Answer) {
    stream.set_nonblocking(false).unwrap();
    stream.set_read_timeout(Some(Duration::from_millis(20))).unwrap();
    let mut write = stream.try_clone().unwrap();
    let mut lines = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    while !stop.load(Ordering::SeqCst) {
        match lines.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) if line.ends_with('\n') => {
                let request = Json.parse_to_json_element(line.trim());
                for back in answer(&request) {
                    write.write_all(format!("{back}\n").as_bytes()).unwrap();
                }
                line.clear();
            }
            // (a part of a line, or nothing yet: read on)
            _ => {}
        }
    }
    let _ = stream.shutdown(std::net::Shutdown::Both);
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn result(request: &Value, result: Value) -> String {
    json!({ "id": request.at("id"), "result": result }).to_string()
}

const TWO: &str = r#"[{"id":"p1","name":"Kasım's PC","platform":"linux","online":true,"takes_fling":true},
                      {"id":"p2","name":"Old Tablet","platform":"android","online":false,"takes_fling":false}]"#;

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name)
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
        timeout_millis = 10_000,
        condition = || !rule.on_all_nodes_with_text(&t2).is_empty()
    ));
}

fn wait(what: &str, f: impl Fn() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(start.elapsed() < Duration::from_secs(10), "waited too long for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The app with a song in a folder of the user's (the library's screens show), its Devices tab opened.
fn open_devices(home: &Path) -> KompozTestRule {
    let song = home.join("Music/A/x.flac");
    std::fs::create_dir_all(song.parent().unwrap()).unwrap();
    std::fs::copy(data("tone.flac"), &song).unwrap();
    settings::add_folder(home.join("Music/A"));
    let title = tini::platform::desktop::scan::read_tags(&song).unwrap().title.unwrap();
    while pop() {}
    set_tab(Tab::Tracks);
    let rule = KompozTestRule::new(tini::App);
    wait_for_text(&rule, &title);
    let name = text(Res::string::tab_devices());
    let tab = has_content_description(&name, false, false).or(has_text(&name, false, false).and(has_role(Role::Tab)));
    named_args!(rule.on_node(tab)).perform_click();
    rule
}

#[test]
fn devices_through_the_socket() {
    on_the_ui_thread(|| {
        let home = setup();
        let _konrul = fake(|r| match r.at("method").str() {
            Some("devices") => vec![result(r, Json.parse_to_json_element(TWO))],
            _ => vec![json!({ "id": r.at("id"), "error": { "code": "unknown_method" } }).to_string()],
        });
        // (a song in a folder of the user's: the library's screens show)
        let rule = open_devices(home);
        wait_for_text(&rule, "Kasım's PC");
        rule.on_node_with_text("Old Tablet").assert_exists();
    });
}

#[test]
fn missing_socket_is_not_running() {
    on_the_ui_thread(|| {
        setup();
        let start = Instant::now();
        assert_eq!(bridge().konrul_call(r#"{"id":1,"method":"devices","params":{}}"#), None);
        assert_eq!(read_devices(), KonrulState::Missing(tini_konrul::reason("not_running")));
        assert!(start.elapsed() < Duration::from_secs(1));
        // (a socket left by a Konrul that went: nobody listens)
        std::os::unix::net::UnixListener::bind(konrul::socket_path()).map(drop).unwrap();
        assert_eq!(read_devices(), KonrulState::Missing(tini_konrul::Reason::NotInstalled));
        // (the desktop can't tell a Konrul not installed from one not started: it says start it)
        let _ = std::fs::remove_file(konrul::socket_path());
        let rule = open_devices(home());
        let said = text(Res::string::konrul_not_running());
        assert_eq!(said, "Konrul isn't running. Start Konrul to see your devices here.");
        let turkish = ResourceEnvironment::new(
            LanguageQualifier::new("tr"),
            RegionQualifier::new(""),
            ThemeQualifier::select_by_value(false),
            DensityQualifier::Mdpi,
        );
        assert_eq!(
            run_blocking(get_string_in(&turkish, &Res::string::konrul_not_running())).unwrap(),
            "Konrul çalışmıyor. Cihazlarını burada görmek için Konrul'u başlat."
        );
        wait_for_text(&rule, &said);
        assert!(rule.on_all_nodes_with_text(&text(Res::string::konrul_missing())).is_empty());
    });
}

#[test]
fn silent_socket_times_out() {
    on_the_ui_thread(|| {
        setup();
        assert_eq!(konrul::TIMEOUT, Duration::from_secs(25));
        let _konrul = fake(|_| Vec::new());
        konrul::set_timeout(Duration::from_millis(600));
        let start = Instant::now();
        assert_eq!(bridge().konrul_call(r#"{"id":2,"method":"devices","params":{}}"#), None);
        let took = start.elapsed();
        assert!(took >= Duration::from_millis(500) && took < Duration::from_secs(3), "{took:?}");
        konrul::set_timeout(konrul::TIMEOUT);
    });
}

#[test]
fn a_konrul_that_went_is_asked_anew() {
    on_the_ui_thread(|| {
        setup();
        let first = fake(|r| vec![result(r, json!([]))]);
        assert_eq!(read_devices(), KonrulState::Ready(vec![]));
        drop(first);
        assert_eq!(read_devices(), KonrulState::Missing(tini_konrul::Reason::NotInstalled));
        let _again = fake(|r| vec![result(r, Json.parse_to_json_element(TWO))]);
        assert!(matches!(read_devices(), KonrulState::Ready(v) if v.len() == 2));
    });
}

#[test]
fn download_adds_the_tini_folder() {
    on_the_ui_thread(|| {
        let home = setup();
        // (a folder of the user's that doesn't cover Music/Tını)
        std::fs::create_dir_all(home.join("Music/Other")).unwrap();
        settings::add_folder(home.join("Music/Other"));
        // Konrul as on Linux: files.get puts the file in dest and tells files.got on the same connection.
        let _konrul = fake(|r| match r.at("method").str() {
            Some("files.get") => {
                let dest = PathBuf::from(r.at("params").at("dest").str().unwrap());
                let to = dest.join("Uzak.flac");
                std::fs::copy(data("tone.flac"), &to).unwrap();
                let got = json!({ "event": "files.got", "transfer_id": "t1", "device_id": "p1", "paths": [to.to_string_lossy().into_owned()] });
                vec![result(r, json!({ "transfer_id": "t1" })), got.to_string()]
            }
            Some("transfers") => vec![result(
                r,
                json!([{ "id": "t1", "device_id": "p1", "name": "Uzak.flac", "state": "done", "bytes_done": 10, "bytes_total": 10 }]),
            )],
            _ => vec![json!({ "id": r.at("id"), "error": { "code": "unknown_method" } }).to_string()],
        });
        tini::transfers::download("p1", vec!["/Music/Uzak.flac".into()]);
        wait("files.get", || tini::transfers::running().is_some_and(|r| !r.id.is_empty()));
        while tini::transfers::running().is_some() {
            tini::transfers::poll();
        }
        let tini_dir = home.join("Music/Tını");
        assert!(tini_dir.join("Uzak.flac").is_file());
        assert_eq!(settings::get().folders, vec![home.join("Music/Other"), tini_dir.clone()]);
        wait("the library", || bridge().query_audio().iter().any(|t| t.name == "Uzak.flac"));
    });
}

#[test]
fn a_covered_download_folder_is_not_added() {
    on_the_ui_thread(|| {
        let home = setup();
        std::fs::create_dir_all(home.join("Music")).unwrap();
        settings::add_folder(home.join("Music"));
        let tini_dir = bridge().music_dir().unwrap();
        std::fs::copy(data("tone.flac"), tini_dir.join("Yakın.flac")).unwrap();
        bridge().scan_files(&[tini_dir.join("Yakın.flac").to_string_lossy().into_owned()]);
        assert_eq!(settings::get().folders, vec![home.join("Music")]);
        wait("the library", || bridge().query_audio().iter().any(|t| t.name == "Yakın.flac"));
    });
}

#[test]
fn relay_messages_come_through_the_socket() {
    on_the_ui_thread(|| {
        setup();
        tini::remote::relay::forget();
        // Konrul as on Linux: a message for Tını comes as a line of its own on the connection, kept for `events`.
        let _konrul = fake(|r| match r.at("method").str() {
            Some("status") => {
                let body = tini_konrul::encode(&tini_konrul::Message::Bye(tini_konrul::Bye::default()));
                let message = json!({ "event": "apps.message", "device": "p1", "app": "tini", "body": body });
                vec![result(r, json!({ "api_version": 6, "ready": true, "features": ["apps.relay"] })), message.to_string()]
            }
            _ => vec![json!({ "id": r.at("id"), "error": { "code": "unknown_method" } }).to_string()],
        });
        let got = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mine = got.clone();
        tini::remote::relay::on_message(Box::new(move |i| mine.lock().unwrap().push((i.device, i.message))));
        assert!(tini::remote::relay::available());
        let start = Instant::now();
        assert!(tini::remote::relay::listen_once());
        // (handled on the relay's own thread)
        wait("the message", || !got.lock().unwrap().is_empty());
        assert!(start.elapsed() < Duration::from_secs(5));
        assert_eq!(*got.lock().unwrap(), vec![("p1".to_string(), tini_konrul::Message::Bye(tini_konrul::Bye::default()))]);
        tini::remote::relay::forget();
    });
}
