//! What two Tını instances say to each other through Konrul's app-message relay: the sender hands over tracks (`play`),
//! steers (`control`), the receiver reports (`state`, `ack`), and either side leaves (`take_back`, `bye`).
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
    Bye,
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

pub fn decode(value: &Value) -> Option<Message> {
    if value.get("tini")?.as_u64()? != VERSION {
        return None;
    }
    serde_json::from_value(value.clone()).ok()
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
            round(Message::Control(Control { action, position_ms: None, volume: None }));
        }
        round(Message::State(state()));
        round(Message::Ack(Ack { ok: true, pending: false, error: None }));
        round(Message::Ack(Ack { ok: false, pending: false, error: Some("missing".into()) }));
        round(Message::TakeBack);
        round(Message::Bye);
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
        assert_eq!(encode(&Message::Bye), json!({"tini": 1, "type": "bye"}));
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
    fn a_control_without_optional_fields_decodes() {
        let decoded = decode(&json!({"tini": 1, "type": "control", "action": "pause"}));
        assert_eq!(decoded, Some(Message::Control(Control { action: Action::Pause, position_ms: None, volume: None })));
    }
}
