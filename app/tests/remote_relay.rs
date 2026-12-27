//! Tını to Tını through Konrul's app-message relay, against a fake Konrul (`support/fake_relay.rs`): a message sent
//! reaches the other device's handler, Konrul's refusals become `RelayError`s, a Konrul before API 6 is never used,
//! and one `events` answer feeds both the relay and a transfer's `files.got`, a slow handler never holding up the
//! transfer (messages are handled on the relay's own thread, in order). The tests share the process's relay and fake:
//! they run one at a time.

#[macro_use]
#[path = "support/json.rs"]
mod json;

#[path = "support/fake_relay.rs"]
mod fake_relay;

use json::At;
use kompoz::prelude::JsonElement;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tini::remote::relay::{self, Incoming, RelayError};
use tini_konrul::{Action, Control, Message, encode};

/// One test at a time.
fn one() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the handler got, and on which thread.
type Got = Arc<Mutex<Vec<(Incoming, String)>>>;

/// The fake fresh, the relay's knowledge of Konrul forgotten, and a handler recording what comes.
fn setup() -> (&'static fake_relay::FakeRelay, Got) {
    let fake = fake_relay::install();
    relay::forget();
    let got: Got = Arc::new(Mutex::new(Vec::new()));
    let mine = got.clone();
    relay::on_message(Box::new(move |incoming| {
        let thread = std::thread::current().name().unwrap_or_default().to_string();
        mine.lock().unwrap().push((incoming, thread));
    }));
    (fake, got)
}

/// The messages handled so far, with their devices, once there are `n` (they are handled on the relay's thread);
/// fails after 3 s.
fn handled(got: &Got, n: usize) -> Vec<(String, Message)> {
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        let now: Vec<(String, Message)> =
            got.lock().unwrap().iter().map(|(i, _)| (i.device.clone(), i.message.clone())).collect();
        if now.len() >= n {
            return now;
        }
        assert!(Instant::now() < until, "{} of {n} messages handled", now.len());
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn pause() -> Message {
    Message::Control(Control { action: Action::Pause, position_ms: None, volume: None })
}

#[test]
fn send_reaches_the_other_device() {
    let _one = one();
    let (fake, got) = setup();
    assert!(relay::available());
    assert!(relay::has_tini("b"));
    assert_eq!(relay::send("b", &pause(), true), Ok(()));
    let sent = fake.calls("apps.send");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].at("params"), json!({ "device": "b", "app": "tini", "body": encode(&pause()), "open": true }));
    // (a's own events: nothing for a)
    let before = Instant::now();
    assert!(relay::listen_once());
    // (now the process is b: its events carry a's message, stamped with when it came, handled on the relay's thread)
    fake.as_device("b");
    assert!(relay::listen_once());
    assert_eq!(handled(&got, 1), vec![("a".to_string(), pause())]);
    {
        let got = got.lock().unwrap();
        assert!(got[0].0.received >= before && got[0].0.received <= Instant::now());
        assert_eq!(got[0].1, "tini-relay");
    }
    // (and b answers a)
    assert_eq!(relay::send("a", &Message::Bye(tini_konrul::Bye::default()), false), Ok(()));
    fake.as_device("a");
    assert!(relay::listen_once());
    assert_eq!(handled(&got, 2)[1], ("b".to_string(), Message::Bye(tini_konrul::Bye::default())));
}

#[test]
fn error_codes_map() {
    let _one = one();
    let (fake, _) = setup();
    let rows = [
        ("not_paired", RelayError::NotPaired),
        ("device_offline", RelayError::Offline),
        ("app_missing", RelayError::AppMissing),
        ("too_big", RelayError::TooBig),
        ("not_running", RelayError::NotRunning),
        ("timeout", RelayError::Timeout),
        ("not_allowed", RelayError::NotAllowed),
        ("not_ready", RelayError::Konrul),
        ("whatever", RelayError::Konrul),
    ];
    for (code, want) in rows {
        fake.world().send_error = Some(code.to_string());
        assert_eq!(relay::send("b", &Message::Bye(tini_konrul::Bye::default()), false), Err(want), "{code}");
    }
    // (the same, from the fake's own reasons)
    fake.world().send_error = None;
    assert_eq!(relay::send("nobody", &Message::Bye(tini_konrul::Bye::default()), false), Err(RelayError::NotPaired));
    fake.world().devices.get_mut("b").unwrap().online = false;
    assert_eq!(relay::send("b", &Message::Bye(tini_konrul::Bye::default()), false), Err(RelayError::Offline));
    assert!(!relay::has_tini("b"));
    {
        let mut w = fake.world();
        let b = w.devices.get_mut("b").unwrap();
        b.online = true;
        b.tini = false;
    }
    assert_eq!(relay::send("b", &Message::Bye(tini_konrul::Bye::default()), false), Err(RelayError::AppMissing));
    assert!(!relay::has_tini("b"));
    // (Tını there and not running: refused without `open`, delivered with it)
    {
        let mut w = fake.world();
        let b = w.devices.get_mut("b").unwrap();
        b.tini = true;
        b.running = false;
    }
    assert!(relay::has_tini("b"));
    assert_eq!(relay::send("b", &Message::Bye(tini_konrul::Bye::default()), false), Err(RelayError::NotRunning));
    assert_eq!(relay::send("b", &Message::Bye(tini_konrul::Bye::default()), true), Ok(()));
    // (Konrul's refusals leave the relay on)
    assert!(relay::available());
}

#[test]
fn konrul_without_the_feature_is_unavailable() {
    let _one = one();
    let (fake, got) = setup();
    fake.world().relay = false;
    fake.queue("a", json!({ "event": "apps.message", "device": "b", "app": "tini", "body": encode(&Message::Bye(tini_konrul::Bye::default())) }));
    assert!(!relay::available());
    assert_eq!(relay::send("b", &Message::Bye(tini_konrul::Bye::default()), false), Err(RelayError::Konrul));
    assert!(!relay::has_tini("b"));
    assert!(!relay::listen_once());
    assert!(fake.calls("apps.send").is_empty());
    assert!(fake.calls("apps.has").is_empty());
    assert!(fake.calls("events").is_empty());
    assert!(got.lock().unwrap().is_empty());
    // (asked once for this Konrul)
    assert_eq!(fake.calls("status").len(), 1);
}

#[test]
fn the_listener_finds_konrul_again_as_soon_as_it_is_back() {
    let _one = one();
    let (fake, got) = setup();
    // (Konrul closed, or restarting: the listener can't ask)
    fake.world().down = true;
    assert!(!relay::listen_once());
    // (back: the listener's next ask reaches it, not a minute later, as other devices find this Tını only while it asks)
    fake.world().down = false;
    fake.queue("a", json!({ "event": "apps.message", "device": "b", "app": "tini", "body": encode(&Message::TakeBack) }));
    assert!(relay::listen_once());
    assert_eq!(handled(&got, 1), vec![("b".to_string(), Message::TakeBack)]);
}

#[test]
fn has_reads_installed() {
    let _one = one();
    let (fake, _) = setup();
    assert!(relay::has_tini("b"));
    fake.world().devices.get_mut("b").unwrap().tini = false;
    assert!(!relay::has_tini("b"));
    // (a Konrul refusing, or an answer of another shape: no)
    assert!(!relay::has_tini("nobody"));
    assert_eq!(fake.calls("apps.has").len(), 3);
}

#[test]
fn transfers_still_get_their_events() {
    let _one = one();
    let (fake, got) = setup();
    let files_got = json!({ "event": "files.got", "transfer_id": "t1", "paths": ["/music/a.flac"] });
    let message = json!({ "event": "apps.message", "device": "b", "app": "tini", "body": encode(&Message::TakeBack) });
    // (a transfer asks: the message in the same answer goes to the relay)
    fake.queue("a", files_got.clone());
    fake.queue("a", message.clone());
    assert_eq!(tini::transfers::wait_for_got("t1"), Some(vec!["/music/a.flac".to_string()]));
    assert_eq!(handled(&got, 1), vec![("b".to_string(), Message::TakeBack)]);
    assert_eq!(fake.calls("events").len(), 1);
    // (the relay asks: the files.got in the same answer waits for its transfer)
    got.lock().unwrap().clear();
    fake.queue("a", message);
    fake.queue("a", json!({ "event": "files.got", "transfer_id": "t2", "paths": ["/music/b.flac"] }));
    assert!(relay::listen_once());
    assert_eq!(handled(&got, 1), vec![("b".to_string(), Message::TakeBack)]);
    assert_eq!(tini::transfers::wait_for_got("t2"), Some(vec!["/music/b.flac".to_string()]));
    assert_eq!(fake.calls("events").len(), 2);
}

#[test]
fn a_transfers_ask_keeps_the_other_transfers_events() {
    let _one = one();
    let (fake, _) = setup();
    // (two downloads finished at once: one ask brings both files.got)
    fake.queue("a", json!({ "event": "files.got", "transfer_id": "t1", "paths": ["/music/a.flac"] }));
    fake.queue("a", json!({ "event": "files.got", "transfer_id": "t2", "paths": ["/music/b.flac"] }));
    assert_eq!(tini::transfers::wait_for_got("t1"), Some(vec!["/music/a.flac".to_string()]));
    // (the second one's was kept for it, not asked again)
    assert_eq!(tini::transfers::wait_for_got("t2"), Some(vec!["/music/b.flac".to_string()]));
    assert_eq!(fake.calls("events").len(), 1);
}

#[test]
fn bad_messages_are_dropped() {
    let _one = one();
    let (fake, got) = setup();
    let bodies: [JsonElement; 4] = [
        json!({ "tini": 2, "type": "bye" }),
        json!("not json"),
        json!(r#"{"tini":1,"type":"bye"}"#),
        json!({ "tini": 1, "type": "nonsense" }),
    ];
    for body in bodies {
        fake.queue("a", json!({ "event": "apps.message", "device": "b", "app": "tini", "body": body }));
    }
    // (another app's message, one with no device, one with no app)
    fake.queue("a", json!({ "event": "apps.message", "device": "b", "app": "sergi", "body": encode(&Message::Bye(tini_konrul::Bye::default())) }));
    fake.queue("a", json!({ "event": "apps.message", "app": "tini", "body": encode(&Message::Bye(tini_konrul::Bye::default())) }));
    fake.queue("a", json!({ "event": "apps.message", "device": "b", "body": encode(&Message::Bye(tini_konrul::Bye::default())) }));
    fake.queue("a", json!({ "event": "apps.message", "device": "c", "app": "tini", "body": encode(&Message::TakeBack) }));
    assert!(relay::listen_once());
    // (a body given as a JSON string is read like an object; the last one handled after it, in order)
    let want = vec![("b".to_string(), Message::Bye(tini_konrul::Bye::default())), ("c".to_string(), Message::TakeBack)];
    assert_eq!(handled(&got, 2), want);
}

#[test]
fn slow_handler_does_not_hold_up_a_transfer() {
    let _one = one();
    let (fake, got) = setup();
    let slow = got.clone();
    relay::on_message(Box::new(move |incoming| {
        std::thread::sleep(Duration::from_secs(5));
        slow.lock().unwrap().push((incoming, String::new()));
    }));
    let message = json!({ "event": "apps.message", "device": "b", "app": "tini", "body": encode(&Message::Bye(tini_konrul::Bye::default())) });
    // (the transfer's own ask: the message goes to the relay's thread, the files.got comes back at once)
    fake.queue("a", message.clone());
    fake.queue("a", json!({ "event": "files.got", "transfer_id": "t1", "paths": ["/music/a.flac"] }));
    let start = Instant::now();
    assert_eq!(tini::transfers::wait_for_got("t1"), Some(vec!["/music/a.flac".to_string()]));
    // (the listener's ask: likewise, while the handler still sleeps on the first)
    fake.queue("a", message);
    fake.queue("a", json!({ "event": "files.got", "transfer_id": "t2", "paths": ["/music/b.flac"] }));
    assert!(relay::listen_once());
    assert_eq!(tini::transfers::wait_for_got("t2"), Some(vec!["/music/b.flac".to_string()]));
    assert!(start.elapsed() < Duration::from_secs(1), "{:?}", start.elapsed());
    assert!(got.lock().unwrap().is_empty());
    // (both handled in the end, one after the other: the next test starts with the relay's thread free)
    let until = Instant::now() + Duration::from_secs(15);
    while got.lock().unwrap().len() < 2 {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn transfer_waits_for_the_listeners_ask() {
    let _one = one();
    let (fake, _) = setup();
    // (the listener's ask is under way: Konrul answers it in 300 ms, with the files.got)
    fake.world().events_delay = Some(Duration::from_millis(300));
    fake.queue("a", json!({ "event": "files.got", "transfer_id": "t3", "paths": ["/music/c.flac"] }));
    let listener = std::thread::spawn(relay::listen_once);
    while fake.calls("events").is_empty() {
        std::thread::sleep(Duration::from_millis(2));
    }
    // (the transfer doesn't ask too: it is told when that ask ends)
    let start = Instant::now();
    assert_eq!(tini::transfers::wait_for_got("t3"), Some(vec!["/music/c.flac".to_string()]));
    assert!(start.elapsed() < Duration::from_secs(2));
    assert!(listener.join().unwrap());
    assert_eq!(fake.calls("events").len(), 1);
    fake.world().events_delay = None;
}

#[test]
fn konrul_gone_is_asked_anew() {
    let _one = one();
    let (fake, _) = setup();
    fake.world().relay = false;
    assert!(!relay::available());
    // (a new Konrul connection: asked again)
    fake.world().relay = true;
    relay::forget();
    assert!(relay::available());
    assert_eq!(fake.calls("status").len(), 2);
}

fn play_remote() -> Message {
    Message::PlayRemote(tini_konrul::PlayRemote { device: "p9".into(), paths: vec!["/m/a.mp3".into()], index: 0 })
}

#[test]
fn only_raf_sends_play_remote_and_raf_sends_only_that() {
    let _one = one();
    let (fake, got) = setup();
    fake.queue("a", json!({ "event": "apps.message", "device": "a", "app": "tini", "body": encode(&play_remote()) }));
    fake.queue("a", json!({ "event": "apps.message", "device": "a", "app": "raf", "body": encode(&pause()) }));
    fake.queue("a", json!({ "event": "apps.message", "device": "a", "app": "raf", "body": encode(&play_remote()) }));
    assert!(relay::listen_once());
    assert_eq!(handled(&got, 1), vec![("a".to_string(), play_remote())]);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(got.lock().unwrap().len(), 1);
}

#[test]
fn own_device_is_konrul_s_id_for_this_device() {
    let _one = one();
    let (_fake, _got) = setup();
    assert_eq!(relay::own_device().as_deref(), Some("a"));
}

#[test]
fn play_remote_is_asked_only_from_this_device() {
    let _one = one();
    let (_fake, _got) = setup();
    let r = tini_konrul::PlayRemote { device: "p9".into(), paths: vec!["/m/a.mp3".into(), "/m/b.mp3".into()], index: 1 };
    tini::open_remote::received("b", r.clone());
    assert_eq!(tini::open_remote::pending_open(), None);
    tini::open_remote::received("a", r);
    assert_eq!(
        tini::open_remote::pending_open(),
        tini::open_remote::RemoteOpen::new("p9", vec!["/m/a.mp3".into(), "/m/b.mp3".into()], 1)
    );
}
