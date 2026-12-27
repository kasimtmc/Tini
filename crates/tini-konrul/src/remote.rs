//! Another device's audio (`media.list`) as remote tracks.

use crate::json::{array, string, unsigned};
use kompoz_json::{Json, JsonElement};
use tini_library::Track;

/// An audio file on another device.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RemoteTrack {
    pub device: String,
    /// The item's `id` as `media.list` gave it, given back to Konrul.
    pub item: JsonElement,
    /// The device's own path, for `files.stream` and `files.get`.
    pub path: String,
    pub name: String,
    pub size: u64,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub track: u32,
    pub duration_ms: u64,
    /// Its sound, as Konrul tells it (0: not told): samples a second, bits a sample (lossless files), bits a second.
    pub sample_rate: u32,
    pub bits_per_sample: u32,
    pub bitrate: u32,
}

/// A page of `media.list`.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub offset: usize,
    pub total: usize,
    pub items: Vec<RemoteTrack>,
}

fn text(v: &JsonElement, key: &str) -> String {
    string(v.get(key)).unwrap_or_default().to_string()
}

fn number(v: &JsonElement, key: &str) -> u64 {
    unsigned(v.get(key)).unwrap_or(0)
}

/// A page of `device`'s audio; `None` when `v` has no `items` list. Items without an id are skipped.
pub fn page(device: &str, v: &JsonElement) -> Option<Page> {
    let items = array(v.get("items"))?
        .iter()
        .filter_map(|i| {
            Some(RemoteTrack {
                device: device.to_string(),
                item: i.get("id")?.clone(),
                path: text(i, "path"),
                name: text(i, "name"),
                size: number(i, "size"),
                title: text(i, "title"),
                artist: text(i, "artist"),
                album: text(i, "album"),
                track: number(i, "track") as u32,
                duration_ms: number(i, "duration"),
                sample_rate: number(i, "sample_rate") as u32,
                bits_per_sample: number(i, "bits_per_sample") as u32,
                bitrate: number(i, "bitrate") as u32,
            })
        })
        .collect();
    Some(Page { offset: number(v, "offset") as usize, total: number(v, "total") as usize, items })
}

/// The next page's offset, if there is one.
pub fn next_offset(p: &Page) -> Option<usize> {
    let next = p.offset + p.items.len();
    (!p.items.is_empty() && next < p.total).then_some(next)
}

/// FNV-1a 64 over a tag byte and the fields joined with `\0`, as a negative id (never 0).
fn stable_id(tag: u8, fields: &[&str]) -> i64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mut feed = |b: u8| {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    };
    feed(tag);
    for (i, f) in fields.iter().enumerate() {
        if i > 0 {
            feed(0);
        }
        f.bytes().for_each(&mut feed);
    }
    -((h >> 1) as i64) - 1
}

/// A track's id: negative, the same for the same device and path on every run.
pub fn remote_id(device: &str, path: &str) -> i64 {
    stable_id(b't', &[device, path])
}

/// An album's id: negative, one per device, artist and album.
pub fn remote_album_id(device: &str, artist: &str, album: &str) -> i64 {
    stable_id(b'a', &[device, artist, album])
}

const URI_PREFIX: &str = "konrul:";
const SEP: char = '\u{1f}';

/// The uri a remote track plays from: `konrul:` + device + U+001F + the item id's JSON.
pub fn remote_uri(device: &str, item: &JsonElement) -> String {
    format!("{URI_PREFIX}{device}{SEP}{item}")
}

/// The device and item id of a remote uri.
pub fn parse_remote_uri(uri: &str) -> Option<(String, JsonElement)> {
    let (device, item) = uri.strip_prefix(URI_PREFIX)?.split_once(SEP)?;
    Some((device.to_string(), Json.try_parse_to_json_element(item).ok()?))
}

pub fn is_remote_uri(uri: &str) -> bool {
    uri.starts_with(URI_PREFIX)
}

/// The MIME type of an audio file name by its extension, `""` when the format table should decide from the extension.
pub fn mime_for(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "flac" => "audio/flac",
        "mp3" => "audio/mpeg",
        "ogg" | "oga" => "audio/ogg",
        "opus" => "audio/opus",
        "wav" => "audio/wav",
        "m4a" | "mp4" | "aac" => "audio/mp4",
        _ => "",
    }
}

fn some(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_string())
}

fn flat(s: &str) -> String {
    s.chars().map(|c| if matches!(c, '\t' | '\n' | '\r') { ' ' } else { c }).collect()
}

impl RemoteTrack {
    /// The library's track for it: a negative id, a `konrul:` uri.
    pub fn to_track(&self) -> Track {
        let title = if self.title.is_empty() { self.name.rsplit_once('.').map_or(self.name.as_str(), |(stem, _)| stem).to_string() } else { self.title.clone() };
        Track {
            id: remote_id(&self.device, &self.path),
            uri: remote_uri(&self.device, &self.item),
            path: self.path.clone(),
            name: self.name.clone(),
            mime: mime_for(&self.name).to_string(),
            size: self.size,
            title,
            artist: some(&self.artist),
            album: some(&self.album),
            album_id: remote_album_id(&self.device, &self.artist, &self.album),
            album_artist: some(&self.artist),
            track: self.track,
            disc: 0,
            duration_ms: self.duration_ms,
            sample_rate: self.sample_rate,
            bits_per_sample: self.bits_per_sample,
            bitrate: self.bitrate,
            ..Track::default()
        }
    }

    /// One line, tab-separated; tabs and newlines in the fields become spaces.
    pub fn to_row(&self) -> String {
        let item = self.item.to_string();
        let fields = [&self.device, &item, &self.path, &self.name, &self.size.to_string(), &self.title, &self.artist, &self.album, &self.track.to_string(), &self.duration_ms.to_string(), &self.sample_rate.to_string(), &self.bits_per_sample.to_string(), &self.bitrate.to_string()];
        fields.iter().map(|f| flat(f)).collect::<Vec<_>>().join("\t")
    }

    /// The track of a row `to_row` wrote (one written before the sound was kept: without it).
    pub fn from_row(line: &str) -> Option<RemoteTrack> {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() != 10 && f.len() != 13 {
            return None;
        }
        let sound = |i: usize| f.get(i).map_or(Some(0), |v| v.parse().ok());
        Some(RemoteTrack {
            device: f[0].to_string(),
            item: Json.try_parse_to_json_element(f[1]).ok()?,
            path: f[2].to_string(),
            name: f[3].to_string(),
            size: f[4].parse().ok()?,
            title: f[5].to_string(),
            artist: f[6].to_string(),
            album: f[7].to_string(),
            track: f[8].parse().ok()?,
            duration_ms: f[9].parse().ok()?,
            sample_rate: sound(10)?,
            bits_per_sample: sound(11)?,
            bitrate: sound(12)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(text: &str) -> JsonElement {
        Json.parse_to_json_element(text)
    }

    fn sample() -> JsonElement {
        json(r#"{ "offset": 0, "total": 2, "items": [
            { "id": 42, "name": "01 Su.flac", "path": "/home/k/Music/A/01 Su.flac", "size": 10, "title": "", "artist": "", "album": "", "track": 0, "duration": 1000 },
            { "id": "a:b/c", "name": "x.mp3", "path": "/m/x.mp3", "size": 5, "title": "X", "artist": "Y", "album": "Z", "track": 3, "duration": 2000 }
        ]}"#)
    }

    fn rt(device: &str, path: &str, artist: &str, album: &str) -> RemoteTrack {
        RemoteTrack { device: device.into(), item: JsonElement::from(1), path: path.into(), name: "a.flac".into(), size: 1, title: "t".into(), artist: artist.into(), album: album.into(), track: 1, duration_ms: 1, ..Default::default() }
    }

    #[test]
    fn audio_page_maps_to_tracks() {
        let p = page("d1", &sample()).unwrap();
        let t = p.items[0].to_track();
        assert_eq!(t.title, "01 Su");
        assert_eq!(t.artist, None);
        assert_eq!(t.album, None);
        assert_eq!(t.album_artist, None);
        assert_eq!(t.mime, "audio/flac");
        assert_eq!(t.path, "/home/k/Music/A/01 Su.flac");
        assert_eq!(t.duration_ms, 1000);
        assert_eq!(t.disc, 0);
        assert!(t.id < 0);
        assert!(t.playable());
        assert!(is_remote_uri(&t.uri));
        let t2 = p.items[1].to_track();
        assert_eq!((t2.title.as_str(), t2.artist.as_deref(), t2.album.as_deref(), t2.track), ("X", Some("Y"), Some("Z"), 3));
        assert_eq!(t2.album_artist.as_deref(), Some("Y"));
        assert_eq!(p.items[1].item, JsonElement::from("a:b/c"));
    }

    #[test]
    fn remote_ids_are_stable_negative_and_distinct() {
        assert_eq!(remote_id("d1", "/a.flac"), remote_id("d1", "/a.flac"));
        assert_ne!(remote_id("d1", "/a.flac"), remote_id("d2", "/a.flac"));
        assert_ne!(remote_id("d1", "/a.flac"), remote_id("d1", "/b.flac"));
        assert_ne!(remote_id("d1", "/a.flac"), remote_album_id("d1", "/a.flac", ""));
        for id in [remote_id("d1", "/a"), remote_id("", ""), remote_album_id("d", "a", "b"), remote_album_id("", "", "")] {
            assert!(id < 0);
        }
    }

    #[test]
    fn remote_ids_never_change_across_versions() {
        // (queue.txt and remote.txt keep these ids: a change of the hash would lose a saved queue's remote tracks)
        assert_eq!(remote_id("d1", "/a.flac"), -6688557229707932949);
        assert_eq!(remote_album_id("d1", "Ayla", "Deniz"), -2396523788094796807);
    }

    #[test]
    fn same_album_groups_per_device() {
        let a = rt("d1", "/1", "Y", "X").to_track();
        let b = rt("d1", "/2", "Y", "X").to_track();
        let c = rt("d2", "/1", "Y", "X").to_track();
        assert_eq!(a.album_id, b.album_id);
        assert_ne!(a.album_id, c.album_id);
        assert_ne!(a.id, b.id);
    }

    #[test]
    fn remote_uri_round_trips() {
        for item in [JsonElement::from(42), JsonElement::from("a:b/c")] {
            let u = remote_uri("dev:1", &item);
            assert!(u.starts_with("konrul:"));
            assert!(is_remote_uri(&u));
            assert_eq!(parse_remote_uri(&u), Some(("dev:1".to_string(), item)));
        }
        assert!(!is_remote_uri("content://media/external/audio/media/1"));
        assert_eq!(parse_remote_uri("content://x"), None);
        assert_eq!(parse_remote_uri("konrul:nodivider"), None);
    }

    #[test]
    fn the_sound_konrul_tells_shows_as_the_local_files_does() {
        let v = json(r#"{ "offset": 0, "total": 2, "items": [
            { "id": 1, "name": "a.flac", "path": "/m/a.flac", "size": 1, "duration": 1, "sample_rate": 44100, "bits_per_sample": 16, "bitrate": 842000 },
            { "id": 2, "name": "b.mp3", "path": "/m/b.mp3", "size": 1, "duration": 1 }
        ]}"#);
        let p = page("d", &v).unwrap();
        assert_eq!(p.items[0].to_track().format_line(), "FLAC · 44.1 kHz · 16-bit · 842 kbps");
        // (a Konrul that doesn't tell it: the type alone, as before)
        assert_eq!(p.items[1].to_track().format_line(), "MP3");
        // (kept through a row, and a row written before it read without it)
        let row = p.items[0].to_row();
        assert_eq!(RemoteTrack::from_row(&row), Some(p.items[0].clone()));
        let old: Vec<&str> = row.split('\t').take(10).collect();
        assert_eq!(RemoteTrack::from_row(&old.join("\t")).map(|r| r.sample_rate), Some(0));
    }

    #[test]
    fn remote_row_round_trips() {
        let mut r = rt("d1", "/a/b.flac", "Ar", "Al");
        r.item = JsonElement::from("i:7");
        r.title = "Two\tparts\nhere".into();
        let row = r.to_row();
        assert!(!row.contains('\n'));
        let back = RemoteTrack::from_row(&row).unwrap();
        assert_eq!(back.title, "Two parts here");
        let mut want = r.clone();
        want.title = "Two parts here".into();
        assert_eq!(back, want);
        assert_eq!(RemoteTrack::from_row("junk"), None);
    }

    #[test]
    fn next_offset_stops_at_total() {
        let items = |n| (0..n).map(|_| rt("d", "/a", "", "")).collect::<Vec<_>>();
        assert_eq!(next_offset(&Page { offset: 0, total: 121, items: items(120) }), Some(120));
        assert_eq!(next_offset(&Page { offset: 120, total: 121, items: items(1) }), None);
        assert_eq!(next_offset(&Page { offset: 0, total: 5, items: vec![] }), None);
    }

    #[test]
    fn mime_table() {
        assert_eq!(mime_for("a.FLAC"), "audio/flac");
        assert_eq!(mime_for("a.mp3"), "audio/mpeg");
        assert_eq!(mime_for("a.oga"), "audio/ogg");
        assert_eq!(mime_for("a.opus"), "audio/opus");
        assert_eq!(mime_for("a.wav"), "audio/wav");
        assert_eq!(mime_for("a.aac"), "audio/mp4");
        assert_eq!(mime_for("a.m4a"), "audio/mp4");
        assert_eq!(mime_for("a.wv"), "");
        assert_eq!(mime_for("noext"), "");
    }
}
