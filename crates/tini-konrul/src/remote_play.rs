//! What two Tını instances say to each other through Konrul's app-message relay: the sender hands over tracks (`play`),
//! steers (`control`), the receiver reports (`state`, `ack`), and either side leaves (`take_back`, `bye`). A `bye`
//! says which side leaves (`from`), as two devices may each control the other; one without it is from either.
//! Bodies are JSON objects `{"tini": 1, "type": ...}`; any other version, or anything else, is ignored.

use serde::{Deserialize, Serialize};
use serde_json::Value;

const VERSION: u64 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Message {
    Play(Play),
    Control(Control),
    State(State),
    Ack(Ack),
    TakeBack,
    Bye(Bye),
}

/// The side a device speaks as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    /// The device steering another's Tını.
    Controller,
    /// The device whose Tını plays what it was sent.
    Receiver,
}

/// One side leaves: `from` the controller (it no longer steers) or the receiver (it no longer plays for it); none
/// said (or a side this version doesn't know): either.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bye {
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "side")]
    pub from: Option<Side>,
}

impl Bye {
    /// A `bye` from `side`.
    pub fn from(side: Side) -> Message {
        Message::Bye(Bye { from: Some(side) })
    }
}

/// A side, read leniently: anything but a known one is none.
fn side<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Side>, D::Error> {
    Ok(match Option::<Value>::deserialize(d)?.as_ref().and_then(Value::as_str) {
        Some("controller") => Some(Side::Controller),
        Some("receiver") => Some(Side::Receiver),
        _ => None,
    })
}

/// Start these tracks (the receiving device's own paths) at `index`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Play {
    pub paths: Vec<String>,
    pub index: usize,
    pub position_ms: u64,
    pub playing: bool,
    pub shuffle: bool,
    pub repeat: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Pause,
    Play,
    Next,
    Previous,
    Seek,
    Volume,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Control {
    pub action: Action,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<f32>,
}

/// The receiver's playback, as of `at_ms` on its own clock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
    pub position_ms: u64,
    pub playing: bool,
    pub volume: f32,
    pub at_ms: u64,
}

/// The receiver's answer to `play`; `error` is `missing`, `unplayable`, `scanning` or `refused`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ack {
    pub ok: bool,
    pub pending: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub fn encode(message: &Message) -> Value {
    let mut value = serde_json::to_value(message).expect("messages serialize");
    if let Some(map) = value.as_object_mut() {
        map.insert("tini".into(), VERSION.into());
    }
    value
}

/// Most paths in one `play`, longest path (bytes), and the largest position or duration believed (7 days).
pub const MAX_PATHS: usize = 5000;
pub const MAX_PATH_BYTES: usize = 4096;
pub const MAX_MS: u64 = 7 * 24 * 3600 * 1000;

/// Reads a body. Besides the version, it checks what the receiver would otherwise have to: sizes, `index` inside
/// `paths`, a finite volume (clamped to 0..=1), what `seek` and `volume` need, a known `repeat`, sane times.
pub fn decode(value: &Value) -> Option<Message> {
    if value.get("tini")?.as_u64()? != VERSION {
        return None;
    }
    sanitize(Message::deserialize(value).ok()?)
}

fn volume(v: f32) -> Option<f32> {
    v.is_finite().then(|| v.clamp(0.0, 1.0))
}

fn sanitize(message: Message) -> Option<Message> {
    Some(match message {
        Message::Play(mut p) => {
            if p.paths.is_empty()
                || p.paths.len() > MAX_PATHS
                || p.paths.iter().any(|s| s.len() > MAX_PATH_BYTES)
                || p.index >= p.paths.len()
                || !matches!(p.repeat.as_str(), "off" | "all" | "one")
            {
                return None;
            }
            p.position_ms = p.position_ms.min(MAX_MS);
            Message::Play(p)
        }
        Message::Control(mut c) => {
            c.volume = match c.volume {
                Some(v) => Some(volume(v)?),
                None => None,
            };
            c.position_ms = c.position_ms.map(|p| p.min(MAX_MS));
            match c.action {
                Action::Seek if c.position_ms.is_none() => return None,
                Action::Volume if c.volume.is_none() => return None,
                _ => {}
            }
            Message::Control(c)
        }
        Message::State(mut s) => {
            if s.path.len() > MAX_PATH_BYTES {
                return None;
            }
            s.volume = volume(s.volume)?;
            s.duration_ms = s.duration_ms.min(MAX_MS);
            s.position_ms = s.position_ms.min(MAX_MS);
            s.at_ms = s.at_ms.min(u64::MAX / 2);
            Message::State(s)
        }
        other => other,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn round(message: Message) {
        assert_eq!(decode(&encode(&message)), Some(message));
    }

    fn state() -> State {
        State {
            path: "/m/a.flac".into(),
            title: "T".into(),
            artist: "A".into(),
            album: "B".into(),
            duration_ms: 200_000,
            position_ms: 1_500,
            playing: true,
            volume: 0.5,
            at_ms: 99,
        }
    }

    #[test]
    fn every_message_round_trips() {
        round(Message::Play(Play {
            paths: vec!["/m/a.flac".into(), "/m/b.flac".into()],
            index: 1,
            position_ms: 42,
            playing: true,
            shuffle: false,
            repeat: "all".into(),
        }));
        for action in [Action::Pause, Action::Play, Action::Next, Action::Previous, Action::Seek, Action::Volume] {
            round(Message::Control(Control { action, position_ms: Some(7), volume: Some(0.25) }));
            if !matches!(action, Action::Seek | Action::Volume) {
                round(Message::Control(Control { action, position_ms: None, volume: None }));
            }
        }
        round(Message::State(state()));
        round(Message::Ack(Ack { ok: true, pending: false, error: None }));
        round(Message::Ack(Ack { ok: false, pending: false, error: Some("missing".into()) }));
        round(Message::TakeBack);
        round(Message::Bye(Bye::default()));
        round(Bye::from(Side::Controller));
        round(Bye::from(Side::Receiver));
    }

    #[test]
    fn field_names_are_exact() {
        let play = encode(&Message::Play(Play {
            paths: vec!["p".into()],
            index: 0,
            position_ms: 1,
            playing: false,
            shuffle: true,
            repeat: "off".into(),
        }));
        assert_eq!(
            play,
            json!({"tini": 1, "type": "play", "paths": ["p"], "index": 0, "position_ms": 1, "playing": false, "shuffle": true, "repeat": "off"})
        );
        let control = encode(&Message::Control(Control { action: Action::Seek, position_ms: Some(5), volume: None }));
        assert_eq!(control, json!({"tini": 1, "type": "control", "action": "seek", "position_ms": 5}));
        let st = encode(&Message::State(state()));
        assert_eq!(
            st,
            json!({"tini": 1, "type": "state", "path": "/m/a.flac", "title": "T", "artist": "A", "album": "B",
                   "duration_ms": 200000, "position_ms": 1500, "playing": true, "volume": 0.5, "at_ms": 99})
        );
        let ack = encode(&Message::Ack(Ack { ok: false, pending: true, error: Some("scanning".into()) }));
        assert_eq!(ack, json!({"tini": 1, "type": "ack", "ok": false, "pending": true, "error": "scanning"}));
        assert_eq!(encode(&Message::TakeBack), json!({"tini": 1, "type": "take_back"}));
        assert_eq!(encode(&Message::Bye(Bye::default())), json!({"tini": 1, "type": "bye"}));
        assert_eq!(encode(&Bye::from(Side::Controller)), json!({"tini": 1, "type": "bye", "from": "controller"}));
        assert_eq!(encode(&Bye::from(Side::Receiver)), json!({"tini": 1, "type": "bye", "from": "receiver"}));
    }

    #[test]
    fn actions_are_lowercase_strings() {
        for (action, name) in [
            (Action::Pause, "pause"),
            (Action::Play, "play"),
            (Action::Next, "next"),
            (Action::Previous, "previous"),
            (Action::Seek, "seek"),
            (Action::Volume, "volume"),
        ] {
            assert_eq!(serde_json::to_value(action).unwrap(), json!(name));
        }
    }

    #[test]
    fn other_versions_and_junk_are_ignored() {
        assert_eq!(decode(&json!({"tini": 2, "type": "bye"})), None);
        assert_eq!(decode(&json!({"type": "bye"})), None);
        assert_eq!(decode(&json!({"tini": "1", "type": "bye"})), None);
        assert_eq!(decode(&json!({"tini": 1, "type": "dance"})), None);
        assert_eq!(decode(&json!({"tini": 1, "type": "play"})), None);
        assert_eq!(decode(&json!("bye")), None);
        assert_eq!(decode(&json!([1, 2])), None);
        assert_eq!(decode(&Value::Null), None);
    }

    #[test]
    fn a_bye_without_a_known_side_is_from_either() {
        for body in [json!({"tini": 1, "type": "bye"}), json!({"tini": 1, "type": "bye", "from": "dancer"}), json!({"tini": 1, "type": "bye", "from": 7})] {
            assert_eq!(decode(&body), Some(Message::Bye(Bye { from: None })), "{body}");
        }
        assert_eq!(decode(&json!({"tini": 1, "type": "bye", "from": "receiver"})), Some(Bye::from(Side::Receiver)));
    }

    #[test]
    fn a_control_without_optional_fields_decodes() {
        let decoded = decode(&json!({"tini": 1, "type": "control", "action": "pause"}));
        assert_eq!(decoded, Some(Message::Control(Control { action: Action::Pause, position_ms: None, volume: None })));
    }

    fn play_body() -> Value {
        json!({"tini": 1, "type": "play", "paths": ["a", "b"], "index": 1, "position_ms": 0, "playing": true, "shuffle": false, "repeat": "off"})
    }

    #[test]
    fn play_is_checked() {
        assert!(decode(&play_body()).is_some());
        let mut b = play_body();
        b["paths"] = json!([]);
        b["index"] = json!(0);
        assert_eq!(decode(&b), None);
        let mut b = play_body();
        b["index"] = json!(2);
        assert_eq!(decode(&b), None);
        let mut b = play_body();
        b["paths"] = json!(vec!["x"; MAX_PATHS + 1]);
        assert_eq!(decode(&b), None);
        let mut b = play_body();
        b["paths"] = json!(vec!["x"; MAX_PATHS]);
        assert!(decode(&b).is_some());
        let mut b = play_body();
        b["paths"] = json!(["a", "y".repeat(MAX_PATH_BYTES + 1)]);
        assert_eq!(decode(&b), None);
        let mut b = play_body();
        b["repeat"] = json!("sometimes");
        assert_eq!(decode(&b), None);
        for r in ["off", "all", "one"] {
            let mut b = play_body();
            b["repeat"] = json!(r);
            assert!(decode(&b).is_some());
        }
        let mut b = play_body();
        b["position_ms"] = json!(u64::MAX);
        match decode(&b) {
            Some(Message::Play(p)) => assert_eq!(p.position_ms, MAX_MS),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn controls_need_what_they_use() {
        assert_eq!(decode(&json!({"tini": 1, "type": "control", "action": "seek"})), None);
        assert_eq!(decode(&json!({"tini": 1, "type": "control", "action": "volume"})), None);
        assert_eq!(decode(&json!({"tini": 1, "type": "control", "action": "volume", "volume": 1e39})), None);
        let loud = decode(&json!({"tini": 1, "type": "control", "action": "volume", "volume": 7.0}));
        assert_eq!(loud, Some(Message::Control(Control { action: Action::Volume, position_ms: None, volume: Some(1.0) })));
        let quiet = decode(&json!({"tini": 1, "type": "control", "action": "volume", "volume": -2.0}));
        assert_eq!(quiet, Some(Message::Control(Control { action: Action::Volume, position_ms: None, volume: Some(0.0) })));
        let far = decode(&json!({"tini": 1, "type": "control", "action": "seek", "position_ms": u64::MAX}));
        assert_eq!(far, Some(Message::Control(Control { action: Action::Seek, position_ms: Some(MAX_MS), volume: None })));
    }

    #[test]
    fn state_is_checked() {
        let mut b = encode(&Message::State(state()));
        b["volume"] = json!(1e39);
        assert_eq!(decode(&b), None);
        let mut b = encode(&Message::State(state()));
        b["volume"] = json!(3.0);
        b["duration_ms"] = json!(u64::MAX);
        b["position_ms"] = json!(u64::MAX);
        match decode(&b) {
            Some(Message::State(s)) => {
                assert_eq!((s.volume, s.duration_ms, s.position_ms), (1.0, MAX_MS, MAX_MS));
            }
            other => panic!("{other:?}"),
        }
        let mut b = encode(&Message::State(state()));
        b["path"] = json!("y".repeat(MAX_PATH_BYTES + 1));
        assert_eq!(decode(&b), None);
    }
}
