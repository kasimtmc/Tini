//! The desktop library's index: what was read of each music file, keyed by its canonical path, with the size and
//! modification time it had then (a file is read again only when one of them changed). Kept in
//! `data_dir()/library-index` as text, one file a line, written whole or not at all (a temporary file, synced to
//! the disk, renamed over it); a file that can't be read as an index (corrupt, cut short, another version's) is an empty index: everything
//! is read again.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

/// The index file's first line (another one: the file is ignored).
const HEADER: &str = "tini-library-index 2";

/// What a music file's tags say, as the library keeps it (none / 0: unknown).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub track: u32,
    pub disc: u32,
    pub year: u32,
    pub duration_ms: u64,
    /// The MIME type the file's contents say (an `.ogg`'s Opus or Vorbis); empty: its extension decides.
    pub mime: String,
    /// Its sound: samples a second, bits a sample (lossless files), bits a second.
    pub sample_rate: u32,
    pub bits_per_sample: u32,
    pub bitrate: u32,
}

/// One file of the index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The added folder it was found in (as the settings keep it).
    pub root: PathBuf,
    pub size: u64,
    /// Its modification time, in nanoseconds since 1970.
    pub mtime_ns: u64,
    pub tags: Tags,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    entries: HashMap<String, Entry>,
}

impl Index {
    /// The index kept at `path`; empty if there is none or it can't be read as one (never a panic).
    pub fn load(path: &Path) -> Index {
        std::fs::read(path).ok().and_then(|b| String::from_utf8(b).ok()).and_then(|t| Index::parse(&t)).unwrap_or_default()
    }

    /// Writes the index at `path`: a temporary file next to it, synced to the disk, renamed over it.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        if super::write_whole(path, self.text().as_bytes(), true) { Ok(()) } else { Err(io::Error::other("index not written")) }
    }

    pub fn get(&self, path: &str) -> Option<&Entry> {
        self.entries.get(path)
    }

    pub fn insert(&mut self, path: String, entry: Entry) {
        self.entries.insert(path, entry);
    }

    pub fn remove(&mut self, path: &str) -> Option<Entry> {
        self.entries.remove(path)
    }

    /// Keeps the files `keep` says yes to.
    pub fn retain(&mut self, mut keep: impl FnMut(&str, &Entry) -> bool) {
        self.entries.retain(|k, e| keep(k, e));
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &Entry)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v))
    }

    fn text(&self) -> String {
        let mut out = String::with_capacity(64 + self.entries.len() * 160);
        out.push_str(HEADER);
        out.push('\n');
        let mut keys: Vec<&String> = self.entries.keys().collect();
        keys.sort();
        for k in keys {
            let e = &self.entries[k];
            let t = &e.tags;
            let fields = [
                escape(k),
                escape(e.root.to_str().unwrap_or_default()),
                e.size.to_string(),
                e.mtime_ns.to_string(),
                escape(t.title.as_deref().unwrap_or_default()),
                escape(t.artist.as_deref().unwrap_or_default()),
                escape(t.album.as_deref().unwrap_or_default()),
                escape(t.album_artist.as_deref().unwrap_or_default()),
                t.track.to_string(),
                t.disc.to_string(),
                t.year.to_string(),
                t.duration_ms.to_string(),
                escape(&t.mime),
                t.sample_rate.to_string(),
                t.bits_per_sample.to_string(),
                t.bitrate.to_string(),
            ];
            out.push_str(&fields.join("\t"));
            out.push('\n');
        }
        out
    }

    fn parse(text: &str) -> Option<Index> {
        let mut lines = text.split('\n');
        if lines.next()? != HEADER {
            return None;
        }
        if !text.ends_with('\n') {
            // (cut short mid-line)
            return None;
        }
        let mut entries = HashMap::new();
        for line in lines.filter(|l| !l.is_empty()) {
            let f: Vec<&str> = line.split('\t').collect();
            if f.len() != 16 {
                return None;
            }
            let text = |i: usize| unescape(f[i]);
            let opt = |i: usize| text(i).map(|s| (!s.is_empty()).then_some(s));
            let tags = Tags {
                title: opt(4)?,
                artist: opt(5)?,
                album: opt(6)?,
                album_artist: opt(7)?,
                track: f[8].parse().ok()?,
                disc: f[9].parse().ok()?,
                year: f[10].parse().ok()?,
                duration_ms: f[11].parse().ok()?,
                mime: text(12)?,
                sample_rate: f[13].parse().ok()?,
                bits_per_sample: f[14].parse().ok()?,
                bitrate: f[15].parse().ok()?,
            };
            let path = text(0)?;
            if !path.starts_with('/') {
                return None;
            }
            let entry =
                Entry { root: PathBuf::from(text(1)?), size: f[2].parse().ok()?, mtime_ns: f[3].parse().ok()?, tags };
            entries.insert(path, entry);
        }
        Some(Index { entries })
    }
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out
}

/// `None`: not an escaped text (a lone `\`, an unknown escape).
fn unescape(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        out.push(match chars.next()? {
            '\\' => '\\',
            't' => '\t',
            'n' => '\n',
            'r' => '\r',
            _ => return None,
        });
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_index_round_trips_through_its_text() {
        let mut ix = Index::default();
        let tags = Tags {
            title: Some("A\tB\\c\nd".into()),
            artist: Some("Işıl".into()),
            album: None,
            album_artist: None,
            track: 3,
            disc: 1,
            year: 1987,
            duration_ms: 1234,
            mime: "audio/flac".into(),
            sample_rate: 44100,
            bits_per_sample: 16,
            bitrate: 0,
        };
        ix.insert("/m/a.flac".into(), Entry { root: "/m".into(), size: 9, mtime_ns: 77, tags });
        assert_eq!(Index::parse(&ix.text()), Some(ix.clone()));
        let text = ix.text();
        assert_eq!(Index::parse(&text[..text.len() - 3]), None);
        assert_eq!(Index::parse("garbage\n"), None);
        // (an index of the version before, without the sound: read again)
        assert_eq!(Index::parse(&text.replacen("tini-library-index 2", "tini-library-index 1", 1)), None);
    }
}
