//! Tını to Tını through Konrul's app-message relay, against a fake Konrul (`support/fake_relay.rs`): a message sent
//! reaches the other device's handler, Konrul's refusals become `RelayError`s, a Konrul before API 6 is never used,
//! and one `events` answer feeds both the relay and a transfer's `files.got`. The tests share the process's relay and
//! fake: they run one at a time.

#[path = "support/fake_relay.rs"]
mod fake_relay;

use serde_json::{Value, json};
use std::sync::{Arc, Mutex, MutexGuard};
use tini::remote::relay::{self, RelayError};
use tini_konrul::{Action, Control, Message, encode};

/// One test at a time.
fn one() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the handler got: each message with its device.
type Got = Arc<Mutex<Vec<(String, Message)>>>;

/// The fake fresh, the relay's knowledge of Konrul forgotten, and a handler recording what comes.
fn setup() -> (&'static fake_relay::FakeRelay, Got) {
    let fake = fake_relay::install();
    relay::forget();
    let got = Arc::new(Mutex::new(Vec::new()));
    let mine = got.clone();
    relay::on_message(Box::new(move |device, message| mine.lock().unwrap().push((device, message))));
    (fake, got)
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
    assert_eq!(sent[0]["params"], json!({ "device": "b", "app": "tini", "body": encode(&pause()), "open": true }));
    // (a's own events: nothing for a)
    assert!(relay::listen_once());
    assert!(got.lock().unwrap().is_empty());
    // (now the process is b: its events carry a's message)
    fake.as_device("b");
    assert!(relay::listen_once());
    assert_eq!(*got.lock().unwrap(), vec![("a".to_string(), pause())]);
    // (and b answers a)
    assert_eq!(relay::send("a", &Message::Bye, false), Ok(()));
    fake.as_device("a");
    assert!(relay::listen_once());
    assert_eq!(got.lock().unwrap().last(), Some(&("b".to_string(), Message::Bye)));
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
        ("not_ready", RelayError::Konrul),
        ("whatever", RelayError::Konrul),
    ];
    for (code, want) in rows {
        fake.world().send_error = Some(code.to_string());
        assert_eq!(relay::send("b", &Message::Bye, false), Err(want), "{code}");
    }
    // (the same, from the fake's own reasons)
    fake.world().send_error = None;
    assert_eq!(relay::send("nobody", &Message::Bye, false), Err(RelayError::NotPaired));
    fake.world().devices.get_mut("b").unwrap().online = false;
    assert_eq!(relay::send("b", &Message::Bye, false), Err(RelayError::Offline));
    assert!(!relay::has_tini("b"));
    {
        let mut w = fake.world();
        let b = w.devices.get_mut("b").unwrap();
        b.online = true;
        b.tini = false;
    }
    assert_eq!(relay::send("b", &Message::Bye, false), Err(RelayError::AppMissing));
    assert!(!relay::has_tini("b"));
    // (Konrul's refusals leave the relay on)
    assert!(relay::available());
}

#[test]
fn old_konrul_is_unavailable() {
    let _one = one();
    let (fake, got) = setup();
    fake.world().api = 5;
    fake.queue("a", json!({ "event": "apps.message", "device": "b", "body": encode(&Message::Bye) }));
    assert!(!relay::available());
    assert_eq!(relay::send("b", &Message::Bye, false), Err(RelayError::Konrul));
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
fn konrul_without_apps_is_unavailable() {
    let _one = one();
    let (fake, _) = setup();
    // (API 6 said, the relay not there: the first refusal turns it off)
    fake.world().send_error = Some("unknown_method".into());
    assert!(relay::available());
    assert_eq!(relay::send("b", &Message::Bye, false), Err(RelayError::Konrul));
    assert!(!relay::available());
    assert_eq!(relay::send("b", &Message::Bye, false), Err(RelayError::Konrul));
    assert_eq!(fake.calls("apps.send").len(), 1);
}

#[test]
fn transfers_still_get_their_events() {
    let _one = one();
    let (fake, got) = setup();
    let files_got = json!({ "event": "files.got", "transfer_id": "t1", "paths": ["/music/a.flac"] });
    let message = json!({ "event": "apps.message", "device": "b", "body": encode(&Message::TakeBack) });
    // (a transfer asks: the message in the same answer goes to the relay)
    fake.queue("a", files_got.clone());
    fake.queue("a", message.clone());
    assert_eq!(tini::transfers::wait_for_got("t1"), Some(vec!["/music/a.flac".to_string()]));
    assert_eq!(*got.lock().unwrap(), vec![("b".to_string(), Message::TakeBack)]);
    assert_eq!(fake.calls("events").len(), 1);
    // (the relay asks: the files.got in the same answer waits for its transfer)
    got.lock().unwrap().clear();
    fake.queue("a", message);
    fake.queue("a", json!({ "event": "files.got", "transfer_id": "t2", "paths": ["/music/b.flac"] }));
    assert!(relay::listen_once());
    assert_eq!(*got.lock().unwrap(), vec![("b".to_string(), Message::TakeBack)]);
    assert_eq!(tini::transfers::wait_for_got("t2"), Some(vec!["/music/b.flac".to_string()]));
    assert_eq!(fake.calls("events").len(), 2);
}

#[test]
fn bad_messages_are_dropped() {
    let _one = one();
    let (fake, got) = setup();
    let bodies: [Value; 4] = [
        json!({ "tini": 2, "type": "bye" }),
        json!("not json"),
        json!(r#"{"tini":1,"type":"bye"}"#),
        json!({ "tini": 1, "type": "nonsense" }),
    ];
    for body in bodies {
        fake.queue("a", json!({ "event": "apps.message", "device": "b", "body": body }));
    }
    // (another app's message, and one with no device)
    fake.queue("a", json!({ "event": "apps.message", "device": "b", "app": "sergi", "body": encode(&Message::Bye) }));
    fake.queue("a", json!({ "event": "apps.message", "body": encode(&Message::Bye) }));
    assert!(relay::listen_once());
    // (a body given as a JSON string is read like an object)
    assert_eq!(*got.lock().unwrap(), vec![("b".to_string(), Message::Bye)]);
}

#[test]
fn konrul_gone_is_asked_anew() {
    let _one = one();
    let (fake, _) = setup();
    fake.world().api = 5;
    assert!(!relay::available());
    // (a new Konrul connection: asked again)
    fake.world().api = 6;
    relay::forget();
    assert!(relay::available());
    assert_eq!(fake.calls("status").len(), 2);
}
