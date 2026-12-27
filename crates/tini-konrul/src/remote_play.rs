//! What two Tını instances say to each other through Konrul's app-message relay: the sender hands over tracks (`play`),
//! steers (`control`), the receiver reports (`state`, `ack`), and either side leaves (`take_back`, `bye`). A `bye`
//! says which side leaves (`from`), as two devices may each control the other; one without it is from either.
//! Bodies are JSON objects `{"tini": 1, "type": ...}`; any other version, or anything else, is ignored.
//!
//! Read as strictly as the Tını before read them (devices running it talk to this one): a member left
//! out is its default where it has one, a member of another kind (null too) refuses the body, unknown members are
//! passed over.

use crate::json::{array, flag, number, string, unsigned};
use kompoz_json::{JsonArray, JsonElement, JsonObject, JsonObjectBuilder, build_json_object};

const VERSION: u64 = 1;

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Play(Play),
    Control(Control),
    State(State),
    Ack(Ack),
    TakeBack,
    Bye(Bye),
    /// Another app's word (Raf's, on this device): play songs of another Konrul device.
    PlayRemote(PlayRemote),
}

/// The side a device speaks as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The device steering another's Tını.
    Controller,
    /// The device whose Tını plays what it was sent.
    Receiver,
}

impl Side {
    /// Its name in a body.
    pub fn name(self) -> &'static str {
        match self {
            Side::Controller => "controller",
            Side::Receiver => "receiver",
        }
    }
}

/// One side leaves: `from` the controller (it no longer steers) or the receiver (it no longer plays for it); none
/// said (or a side this version doesn't know): either.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Bye {
    pub from: Option<Side>,
}

impl Bye {
    /// A `bye` from `side`.
    pub fn from(side: Side) -> Message {
        Message::Bye(Bye { from: Some(side) })
    }
}

/// A side, read leniently: anything but a known one (or none) is none.
fn side(v: Option<&JsonElement>) -> Option<Side> {
    match string(v) {
        Some("controller") => Some(Side::Controller),
        Some("receiver") => Some(Side::Receiver),
        _ => None,
    }
}

/// Start these tracks at `index`: `paths` are where each file is on the device that has it, which `tracks` says
/// (with what to show for it) when they aren't all the receiving device's own; no `tracks`: all its own, as before.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Play {
    pub paths: Vec<String>,
    pub index: usize,
    pub position_ms: u64,
    pub playing: bool,
    pub shuffle: bool,
    pub repeat: String,
    /// One for each path, or none (left out of the body then).
    pub tracks: Vec<Item>,
}

/// Play `paths` of `device` (its Konrul id, its own paths) from `index` in place of the queue: Raf's word to the
/// Tını on its own device, streamed as any remote track.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayRemote {
    pub device: String,
    pub paths: Vec<String>,
    pub index: usize,
}

/// Who has a file, as a `play` or a `state` says it: none (or `receiver`) the receiving device, `controller` the
/// device steering it, else another device's Konrul id.
pub const RECEIVER: &str = "receiver";
pub const CONTROLLER: &str = "controller";

/// A path of a `play`: the device that has its file ([`RECEIVER`] when empty, [`CONTROLLER`], or a Konrul id) and
/// what to show for it before (or without) reading it. Every member may be left out (empty texts and zeros are).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Item {
    pub owner: String,
    pub name: String,
    pub size: u64,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
    /// The file's sound, as its library tells it (0: not known).
    pub sample_rate: u32,
    pub bits_per_sample: u32,
    pub bitrate: u32,
}

impl Item {
    /// Its object in a `play`'s `tracks`: the empty texts and the zeros left out.
    pub fn to_json(&self) -> JsonObject {
        build_json_object(|o| {
            put_text(o, "owner", &self.owner);
            put_text(o, "name", &self.name);
            put_number(o, "size", self.size);
            put_text(o, "title", &self.title);
            put_text(o, "artist", &self.artist);
            put_text(o, "album", &self.album);
            put_number(o, "duration_ms", self.duration_ms);
            put_number(o, "sample_rate", self.sample_rate.into());
            put_number(o, "bits_per_sample", self.bits_per_sample.into());
            put_number(o, "bitrate", self.bitrate.into());
        })
    }

    /// An item of a `play`'s `tracks` (an object; any member may be left out).
    fn read(v: &JsonElement) -> Option<Item> {
        let o = v.as_object()?;
        Some(Item {
            owner: or_default(o, "owner", text)?,
            name: or_default(o, "name", text)?,
            size: or_default(o, "size", unsigned)?,
            title: or_default(o, "title", text)?,
            artist: or_default(o, "artist", text)?,
            album: or_default(o, "album", text)?,
            duration_ms: or_default(o, "duration_ms", unsigned)?,
            sample_rate: or_default(o, "sample_rate", unsigned32)?,
            bits_per_sample: or_default(o, "bits_per_sample", unsigned32)?,
            bitrate: or_default(o, "bitrate", unsigned32)?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Pause,
    Play,
    Next,
    Previous,
    Seek,
    Volume,
}

impl Action {
    /// Its name in a body.
    pub fn name(self) -> &'static str {
        match self {
            Action::Pause => "pause",
            Action::Play => "play",
            Action::Next => "next",
            Action::Previous => "previous",
            Action::Seek => "seek",
            Action::Volume => "volume",
        }
    }

    fn read(v: Option<&JsonElement>) -> Option<Action> {
        Some(match string(v)? {
            "pause" => Action::Pause,
            "play" => Action::Play,
            "next" => Action::Next,
            "previous" => Action::Previous,
            "seek" => Action::Seek,
            "volume" => Action::Volume,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Control {
    pub action: Action,
    pub position_ms: Option<u64>,
    pub volume: Option<f32>,
}

/// The receiver's playback, as of `at_ms` on its own clock: its song's file at `path` on `owner`'s device (as a
/// [`Item`]'s: none, the receiver's own; left out of the body when empty).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    pub owner: String,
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
#[derive(Debug, Clone, PartialEq)]
pub struct Ack {
    pub ok: bool,
    pub pending: bool,
    pub error: Option<String>,
}

fn put_text(o: &mut JsonObjectBuilder, key: &str, text: &str) {
    if !text.is_empty() {
        o.put(key, text);
    }
}

fn put_number(o: &mut JsonObjectBuilder, key: &str, n: u64) {
    if n != 0 {
        o.put(key, n);
    }
}

/// A volume as the Tını before wrote it (an f32 widened to an f64).
fn put_volume(o: &mut JsonObjectBuilder, key: &str, volume: f32) {
    o.put(key, f64::from(volume));
}

/// A body: the version, the type, then the message's members in the order the Tını before wrote them.
pub fn encode(message: &Message) -> JsonElement {
    build_json_object(|o| {
        o.put("tini", VERSION);
        match message {
            Message::Play(p) => {
                o.put("type", "play");
                o.put("paths", p.paths.iter().map(String::as_str).collect::<JsonArray>());
                o.put("index", p.index);
                o.put("position_ms", p.position_ms);
                o.put("playing", p.playing);
                o.put("shuffle", p.shuffle);
                o.put("repeat", p.repeat.as_str());
                if !p.tracks.is_empty() {
                    o.put("tracks", p.tracks.iter().map(Item::to_json).collect::<JsonArray>());
                }
            }
            Message::Control(c) => {
                o.put("type", "control");
                o.put("action", c.action.name());
                if let Some(at) = c.position_ms {
                    o.put("position_ms", at);
                }
                if let Some(v) = c.volume {
                    put_volume(o, "volume", v);
                }
            }
            Message::State(s) => {
                o.put("type", "state");
                put_text(o, "owner", &s.owner);
                o.put("path", s.path.as_str());
                o.put("title", s.title.as_str());
                o.put("artist", s.artist.as_str());
                o.put("album", s.album.as_str());
                o.put("duration_ms", s.duration_ms);
                o.put("position_ms", s.position_ms);
                o.put("playing", s.playing);
                put_volume(o, "volume", s.volume);
                o.put("at_ms", s.at_ms);
            }
            Message::Ack(a) => {
                o.put("type", "ack");
                o.put("ok", a.ok);
                o.put("pending", a.pending);
                if let Some(e) = &a.error {
                    o.put("error", e.as_str());
                }
            }
            Message::TakeBack => {
                o.put("type", "take_back");
            }
            Message::PlayRemote(r) => {
                o.put("type", "play_remote");
                o.put("device", r.device.as_str());
                o.put("paths", r.paths.iter().map(String::as_str).collect::<JsonArray>());
                o.put("index", r.index);
            }
            Message::Bye(b) => {
                o.put("type", "bye");
                if let Some(side) = b.from {
                    o.put("from", side.name());
                }
            }
        }
    })
    .into()
}

/// Most paths in one `play`, longest path (bytes), and the largest position or duration believed (7 days).
pub const MAX_PATHS: usize = 5000;
pub const MAX_PATH_BYTES: usize = 4096;
pub const MAX_MS: u64 = 7 * 24 * 3600 * 1000;
/// The longest owner (a Konrul device id), and the longest text shown for a track (longer: cut).
pub const MAX_OWNER_BYTES: usize = 256;
pub const MAX_TEXT_BYTES: usize = 1024;

/// `text` cut to [`MAX_TEXT_BYTES`], at a character's start.
fn cap(text: &mut String) {
    if text.len() > MAX_TEXT_BYTES {
        let mut at = MAX_TEXT_BYTES;
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        text.truncate(at);
    }
}

/// Reads a body. Besides the version, it checks what the receiver would otherwise have to: sizes, `index` inside
/// `paths`, a finite volume (clamped to 0..=1), what `seek` and `volume` need, a known `repeat`, sane times.
pub fn decode(value: &JsonElement) -> Option<Message> {
    let o = value.as_object()?;
    if unsigned(o.get_ref("tini"))? != VERSION {
        return None;
    }
    sanitize(read(o)?)
}

fn text(v: Option<&JsonElement>) -> Option<String> {
    string(v).map(str::to_string)
}

fn unsigned32(v: Option<&JsonElement>) -> Option<u32> {
    unsigned(v).and_then(|n| u32::try_from(n).ok())
}

fn size(v: Option<&JsonElement>) -> Option<usize> {
    unsigned(v).and_then(|n| usize::try_from(n).ok())
}

/// An f32 as the Tını before read one: any number, narrowed (one too large for an f32 is infinite).
fn float(v: Option<&JsonElement>) -> Option<f32> {
    number(v).map(|n| n as f32)
}

fn texts(v: Option<&JsonElement>) -> Option<Vec<String>> {
    array(v)?.iter().map(|p| text(Some(p))).collect()
}

fn items(v: Option<&JsonElement>) -> Option<Vec<Item>> {
    array(v)?.iter().map(Item::read).collect()
}

/// A member every body of its type has: refused when missing or of another kind.
fn required<T>(o: &JsonObject, key: &str, read: fn(Option<&JsonElement>) -> Option<T>) -> Option<T> {
    read(o.get_ref(key))
}

/// A member that may be left out (its default then); one of another kind (null too) refuses the body.
fn or_default<T: Default>(o: &JsonObject, key: &str, read: fn(Option<&JsonElement>) -> Option<T>) -> Option<T> {
    match o.get_ref(key) {
        None => Some(T::default()),
        v => read(v),
    }
}

/// A member that may be left out or null (none then); one of another kind refuses the body.
fn optional<T>(o: &JsonObject, key: &str, read: fn(Option<&JsonElement>) -> Option<T>) -> Option<Option<T>> {
    match o.get_ref(key) {
        None => Some(None),
        Some(v) if v.is_null() => Some(None),
        v => read(v).map(Some),
    }
}

/// A body's message by its `type` (unchecked yet).
fn read(o: &JsonObject) -> Option<Message> {
    Some(match string(o.get_ref("type"))? {
        "play" => Message::Play(Play {
            paths: required(o, "paths", texts)?,
            index: required(o, "index", size)?,
            position_ms: required(o, "position_ms", unsigned)?,
            playing: required(o, "playing", flag)?,
            shuffle: required(o, "shuffle", flag)?,
            repeat: required(o, "repeat", text)?,
            tracks: or_default(o, "tracks", items)?,
        }),
        "control" => Message::Control(Control {
            action: required(o, "action", Action::read)?,
            position_ms: optional(o, "position_ms", unsigned)?,
            volume: optional(o, "volume", float)?,
        }),
        "state" => Message::State(State {
            owner: or_default(o, "owner", text)?,
            path: required(o, "path", text)?,
            title: required(o, "title", text)?,
            artist: required(o, "artist", text)?,
            album: required(o, "album", text)?,
            duration_ms: required(o, "duration_ms", unsigned)?,
            position_ms: required(o, "position_ms", unsigned)?,
            playing: required(o, "playing", flag)?,
            volume: required(o, "volume", float)?,
            at_ms: required(o, "at_ms", unsigned)?,
        }),
        "ack" => Message::Ack(Ack {
            ok: required(o, "ok", flag)?,
            pending: required(o, "pending", flag)?,
            error: optional(o, "error", text)?,
        }),
        "take_back" => Message::TakeBack,
        "play_remote" => Message::PlayRemote(PlayRemote {
            device: required(o, "device", text)?,
            paths: required(o, "paths", texts)?,
            index: or_default(o, "index", size)?,
        }),
        "bye" => Message::Bye(Bye { from: side(o.get_ref("from")) }),
        _ => return None,
    })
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
            if !p.tracks.is_empty() && p.tracks.len() != p.paths.len() {
                return None;
            }
            for t in &mut p.tracks {
                if t.owner.len() > MAX_OWNER_BYTES {
                    return None;
                }
                for text in [&mut t.name, &mut t.title, &mut t.artist, &mut t.album] {
                    cap(text);
                }
                t.duration_ms = t.duration_ms.min(MAX_MS);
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
            if s.path.len() > MAX_PATH_BYTES || s.owner.len() > MAX_OWNER_BYTES {
                return None;
            }
            s.volume = volume(s.volume)?;
            s.duration_ms = s.duration_ms.min(MAX_MS);
            s.position_ms = s.position_ms.min(MAX_MS);
            s.at_ms = s.at_ms.min(u64::MAX / 2);
            Message::State(s)
        }
        Message::PlayRemote(r) => {
            if r.device.is_empty()
                || r.paths.is_empty()
                || r.paths.len() > MAX_PATHS
                || r.paths.iter().any(|p| p.is_empty() || p.len() > MAX_PATH_BYTES)
                || r.index >= r.paths.len()
            {
                return None;
            }
            Message::PlayRemote(r)
        }
        other => other,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kompoz_json::Json;

    fn json(text: &str) -> JsonElement {
        Json.parse_to_json_element(text)
    }

    /// `body` with its member `key` set to `value` (bodies are immutable: a new one).
    fn with(body: &JsonElement, key: &str, value: impl Into<JsonElement>) -> JsonElement {
        let mut members = body.json_object().entries();
        let value = value.into();
        match members.iter_mut().find(|(k, _)| k == key) {
            Some(member) => member.1 = value,
            None => members.push((key.to_string(), value)),
        }
        JsonObject::new(members).into()
    }

    fn strings<'a>(texts: impl IntoIterator<Item = &'a str>) -> JsonArray {
        texts.into_iter().collect()
    }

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
            ..Default::default()
        }
    }

    #[test]
    fn a_play_says_who_has_each_file() {
        let item = |owner: &str| Item { owner: owner.into(), title: "T".into(), duration_ms: 9, sample_rate: 44_100, bits_per_sample: 16, bitrate: 842, ..Default::default() };
        let play = Play {
            paths: vec!["/m/a.flac".into(), "/m/b.flac".into(), "/m/c.flac".into()],
            repeat: "off".into(),
            tracks: vec![item(""), item(CONTROLLER), item("third-device")],
            ..Default::default()
        };
        round(Message::Play(play.clone()));
        round(Message::State(State { owner: CONTROLLER.into(), ..state() }));
        // (one for each path, or none)
        let short = Play { tracks: vec![item("")], ..play.clone() };
        assert_eq!(decode(&encode(&Message::Play(short))), None);
        // (an owner too long to be a device's id: refused; a title too long: cut)
        let long_owner = Play { tracks: vec![item(&"x".repeat(MAX_OWNER_BYTES + 1)), item(""), item("")], ..play.clone() };
        assert_eq!(decode(&encode(&Message::Play(long_owner))), None);
        let mut long_title = play.clone();
        long_title.tracks[0].title = "ş".repeat(MAX_TEXT_BYTES);
        let Some(Message::Play(read)) = decode(&encode(&Message::Play(long_title))) else { panic!("refused") };
        assert!(read.tracks[0].title.len() <= MAX_TEXT_BYTES && read.tracks[0].title.starts_with('ş'));
        // (a play of before: no tracks, all the receiver's own)
        let old = json(r#"{ "tini": 1, "type": "play", "paths": ["/m/a.flac"], "index": 0, "position_ms": 0, "playing": true, "shuffle": false, "repeat": "off" }"#);
        assert!(matches!(decode(&old), Some(Message::Play(p)) if p.tracks.is_empty()));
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
            ..Default::default()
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
            ..Default::default()
        }));
        assert_eq!(
            play,
            json(r#"{"tini": 1, "type": "play", "paths": ["p"], "index": 0, "position_ms": 1, "playing": false, "shuffle": true, "repeat": "off"}"#)
        );
        let control = encode(&Message::Control(Control { action: Action::Seek, position_ms: Some(5), volume: None }));
        assert_eq!(control, json(r#"{"tini": 1, "type": "control", "action": "seek", "position_ms": 5}"#));
        let st = encode(&Message::State(state()));
        assert_eq!(
            st,
            json(r#"{"tini": 1, "type": "state", "path": "/m/a.flac", "title": "T", "artist": "A", "album": "B",
                   "duration_ms": 200000, "position_ms": 1500, "playing": true, "volume": 0.5, "at_ms": 99}"#)
        );
        let ack = encode(&Message::Ack(Ack { ok: false, pending: true, error: Some("scanning".into()) }));
        assert_eq!(ack, json(r#"{"tini": 1, "type": "ack", "ok": false, "pending": true, "error": "scanning"}"#));
        assert_eq!(encode(&Message::TakeBack), json(r#"{"tini": 1, "type": "take_back"}"#));
        assert_eq!(encode(&Message::Bye(Bye::default())), json(r#"{"tini": 1, "type": "bye"}"#));
        assert_eq!(encode(&Bye::from(Side::Controller)), json(r#"{"tini": 1, "type": "bye", "from": "controller"}"#));
        assert_eq!(encode(&Bye::from(Side::Receiver)), json(r#"{"tini": 1, "type": "bye", "from": "receiver"}"#));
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
            assert_eq!(action.name(), name);
        }
    }

    #[test]
    fn other_versions_and_junk_are_ignored() {
        assert_eq!(decode(&json(r#"{"tini": 2, "type": "bye"}"#)), None);
        assert_eq!(decode(&json(r#"{"type": "bye"}"#)), None);
        assert_eq!(decode(&json(r#"{"tini": "1", "type": "bye"}"#)), None);
        assert_eq!(decode(&json(r#"{"tini": 1, "type": "dance"}"#)), None);
        assert_eq!(decode(&json(r#"{"tini": 1, "type": "play"}"#)), None);
        assert_eq!(decode(&json(r#""bye""#)), None);
        assert_eq!(decode(&json(r#"[1, 2]"#)), None);
        assert_eq!(decode(&JsonElement::default()), None);
    }

    #[test]
    fn a_bye_without_a_known_side_is_from_either() {
        for body in [json(r#"{"tini": 1, "type": "bye"}"#), json(r#"{"tini": 1, "type": "bye", "from": "dancer"}"#), json(r#"{"tini": 1, "type": "bye", "from": 7}"#)] {
            assert_eq!(decode(&body), Some(Message::Bye(Bye { from: None })), "{body}");
        }
        assert_eq!(decode(&json(r#"{"tini": 1, "type": "bye", "from": "receiver"}"#)), Some(Bye::from(Side::Receiver)));
    }

    #[test]
    fn a_control_without_optional_fields_decodes() {
        let decoded = decode(&json(r#"{"tini": 1, "type": "control", "action": "pause"}"#));
        assert_eq!(decoded, Some(Message::Control(Control { action: Action::Pause, position_ms: None, volume: None })));
    }

    #[test]
    fn members_are_read_as_strictly_as_before() {
        // (unknown members passed over, a member left out its default where it has one)
        let extra = json(r#"{"tini": 1, "type": "take_back", "why": "bored"}"#);
        assert_eq!(decode(&extra), Some(Message::TakeBack));
        let bare = json(r#"{"tini": 1, "type": "play", "paths": ["a"], "index": 0, "position_ms": 0, "playing": true, "shuffle": false, "repeat": "off", "tracks": [{}]}"#);
        assert!(matches!(decode(&bare), Some(Message::Play(p)) if p.tracks == vec![Item::default()]));
        let nulls = json(r#"{"tini": 1, "type": "ack", "ok": true, "pending": false, "error": null}"#);
        assert_eq!(decode(&nulls), Some(Message::Ack(Ack { ok: true, pending: false, error: None })));
        // (a member of another kind refuses the body: a string for a number, a number for a boolean, null for a list,
        // a fraction for a whole number, one too large for its field)
        for (key, value) in [
            ("index", json(r#""0""#)),
            ("playing", json("1")),
            ("tracks", JsonElement::default()),
            ("position_ms", json("1.5")),
            ("tracks", json(r#"[{"sample_rate": 4294967296}]"#)),
            ("tracks", json(r#"[{"owner": 7}]"#)),
        ] {
            assert_eq!(decode(&with(&play_body(), key, value.clone())), None, "{key}: {value}");
        }
        assert_eq!(decode(&json(r#"{"tini": 1, "type": "control", "action": "seek", "position_ms": "5"}"#)), None);
        assert_eq!(decode(&json(r#"{"tini": 1, "type": "control", "action": 3}"#)), None);
        assert_eq!(decode(&json(r#"{"tini": 1.0, "type": "bye"}"#)), None);
        // (a whole volume is a number too)
        let whole = decode(&json(r#"{"tini": 1, "type": "control", "action": "volume", "volume": 1}"#));
        assert_eq!(whole, Some(Message::Control(Control { action: Action::Volume, position_ms: None, volume: Some(1.0) })));
    }

    fn play_body() -> JsonElement {
        json(r#"{"tini": 1, "type": "play", "paths": ["a", "b"], "index": 1, "position_ms": 0, "playing": true, "shuffle": false, "repeat": "off"}"#)
    }

    #[test]
    fn play_is_checked() {
        assert!(decode(&play_body()).is_some());
        let mut b = play_body();
        b = with(&b, "paths", strings([]));
        b = with(&b, "index", 0);
        assert_eq!(decode(&b), None);
        let mut b = play_body();
        b = with(&b, "index", 2);
        assert_eq!(decode(&b), None);
        let mut b = play_body();
        b = with(&b, "paths", strings(vec!["x"; MAX_PATHS + 1]));
        assert_eq!(decode(&b), None);
        let mut b = play_body();
        b = with(&b, "paths", strings(vec!["x"; MAX_PATHS]));
        assert!(decode(&b).is_some());
        let mut b = play_body();
        b = with(&b, "paths", strings(["a", "y".repeat(MAX_PATH_BYTES + 1).as_str()]));
        assert_eq!(decode(&b), None);
        let mut b = play_body();
        b = with(&b, "repeat", "sometimes");
        assert_eq!(decode(&b), None);
        for r in ["off", "all", "one"] {
            let mut b = play_body();
            b = with(&b, "repeat", r);
            assert!(decode(&b).is_some());
        }
        let mut b = play_body();
        b = with(&b, "position_ms", u64::MAX);
        match decode(&b) {
            Some(Message::Play(p)) => assert_eq!(p.position_ms, MAX_MS),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn controls_need_what_they_use() {
        assert_eq!(decode(&json(r#"{"tini": 1, "type": "control", "action": "seek"}"#)), None);
        assert_eq!(decode(&json(r#"{"tini": 1, "type": "control", "action": "volume"}"#)), None);
        assert_eq!(decode(&json(r#"{"tini": 1, "type": "control", "action": "volume", "volume": 1e39}"#)), None);
        let loud = decode(&json(r#"{"tini": 1, "type": "control", "action": "volume", "volume": 7.0}"#));
        assert_eq!(loud, Some(Message::Control(Control { action: Action::Volume, position_ms: None, volume: Some(1.0) })));
        let quiet = decode(&json(r#"{"tini": 1, "type": "control", "action": "volume", "volume": -2.0}"#));
        assert_eq!(quiet, Some(Message::Control(Control { action: Action::Volume, position_ms: None, volume: Some(0.0) })));
        let far = decode(&json(&format!(r#"{{"tini": 1, "type": "control", "action": "seek", "position_ms": {}}}"#, u64::MAX)));
        assert_eq!(far, Some(Message::Control(Control { action: Action::Seek, position_ms: Some(MAX_MS), volume: None })));
    }

    #[test]
    fn state_is_checked() {
        let mut b = encode(&Message::State(state()));
        b = with(&b, "volume", 1e39);
        assert_eq!(decode(&b), None);
        let mut b = encode(&Message::State(state()));
        b = with(&b, "volume", 3.0);
        b = with(&b, "duration_ms", u64::MAX);
        b = with(&b, "position_ms", u64::MAX);
        match decode(&b) {
            Some(Message::State(s)) => {
                assert_eq!((s.volume, s.duration_ms, s.position_ms), (1.0, MAX_MS, MAX_MS));
            }
            other => panic!("{other:?}"),
        }
        let mut b = encode(&Message::State(state()));
        b = with(&b, "path", "y".repeat(MAX_PATH_BYTES + 1));
        assert_eq!(decode(&b), None);
    }

    #[test]
    fn play_remote_is_read_and_written() {
        let m = decode(&json(r#"{"tini":1,"type":"play_remote","device":"p9","paths":["/m/a.mp3","/m/b.flac"],"index":1}"#));
        let want = PlayRemote { device: "p9".into(), paths: vec!["/m/a.mp3".into(), "/m/b.flac".into()], index: 1 };
        assert_eq!(m, Some(Message::PlayRemote(want.clone())));
        assert_eq!(decode(&encode(&Message::PlayRemote(want))), m);
        // (no index: the first)
        let m = decode(&json(r#"{"tini":1,"type":"play_remote","device":"p9","paths":["/m/a.mp3"]}"#));
        assert!(matches!(m, Some(Message::PlayRemote(PlayRemote { index: 0, .. }))));
    }

    #[test]
    fn play_remote_is_checked() {
        let ok = encode(&Message::PlayRemote(PlayRemote { device: "p9".into(), paths: vec!["/a".into(), "/b".into()], index: 0 }));
        assert!(decode(&ok).is_some());
        for bad in [
            with(&ok, "device", ""),
            with(&ok, "device", 3),
            with(&ok, "paths", JsonArray::default()),
            with(&ok, "paths", ["/a", ""].into_iter().collect::<JsonArray>()),
            with(&ok, "paths", ["y".repeat(MAX_PATH_BYTES + 1)].iter().map(String::as_str).collect::<JsonArray>()),
            with(&ok, "index", 2),
            with(&ok, "index", "0"),
        ] {
            assert_eq!(decode(&bad), None);
        }
        let many: JsonArray = std::iter::repeat_n("/a", MAX_PATHS + 1).collect();
        assert_eq!(decode(&with(&ok, "paths", many)), None);
    }
}
