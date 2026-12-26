//! A track's tags as Tını edits them, read and written through KompozR's audio tags over a file the platform opens:
//! the fields the editor shows, an edit that sets only what the user touched, what an album's files share, and the
//! editor's text rules. Platform-free: the save flow opens the files and asks for consent.

use kompoz::audio_tags::{AudioTags, Picture, PictureType};
use tini_library::Track;

/// The editable fields of one file, as read (none: the file has no such tag).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Fields {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub track: Option<u32>,
    pub track_total: Option<u32>,
    pub disc: Option<u32>,
    pub disc_total: Option<u32>,
    pub year: Option<i32>,
}

/// What the user changed: each field's outer `None` = untouched (never set, even to its own value), `Some(None)` =
/// removed, `Some(Some(v))` = set to `v`. The cover: a JPEG (already scaled, longest side at most 1000 px) as the
/// front cover, or the front cover removed.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Edit {
    pub title: Option<Option<String>>,
    pub artist: Option<Option<String>>,
    pub album: Option<Option<String>>,
    pub album_artist: Option<Option<String>>,
    pub genre: Option<Option<String>>,
    pub track: Option<Option<u32>>,
    pub track_total: Option<Option<u32>>,
    pub disc: Option<Option<u32>>,
    pub disc_total: Option<Option<u32>>,
    pub year: Option<Option<i32>>,
    pub cover: Option<Option<Vec<u8>>>,
}

/// What an album's files share (the album editor's fields): `Some(v)` where every file agrees (`Some(None)`: none
/// has it), `None` where they differ.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Shared {
    pub album: Option<Option<String>>,
    pub album_artist: Option<Option<String>>,
    pub genre: Option<Option<String>>,
    pub year: Option<Option<i32>>,
}

/// A number of a "number/total" pair, 0 counting as none (ID3's and MP4's pairs keep a removed number as 0 while
/// their total stays).
fn known(n: Option<u32>) -> Option<u32> {
    n.filter(|&n| n > 0)
}

/// The file's editable fields (a track or disc number or total of 0: none) and its front cover's bytes (else its
/// first picture's).
pub fn read_fields(tags: &AudioTags) -> (Fields, Option<Vec<u8>>) {
    let fields = Fields {
        title: tags.title(),
        artist: tags.artist(),
        album: tags.album(),
        album_artist: tags.album_artist(),
        genre: tags.genre(),
        track: known(tags.track_number()),
        track_total: known(tags.track_total()),
        disc: known(tags.disc_number()),
        disc_total: known(tags.disc_total()),
        year: tags.year(),
    };
    (fields, tags.front_cover().map(|p| p.data))
}

/// The edit's touched fields set on the tags (the next save writes them); the others are left as read.
pub fn apply(tags: &mut AudioTags, edit: &Edit) {
    if let Some(v) = &edit.title {
        tags.set_title(v.clone());
    }
    if let Some(v) = &edit.artist {
        tags.set_artist(v.clone());
    }
    if let Some(v) = &edit.album {
        tags.set_album(v.clone());
    }
    if let Some(v) = &edit.album_artist {
        tags.set_album_artist(v.clone());
    }
    if let Some(v) = &edit.genre {
        tags.set_genre(v.clone());
    }
    if let Some(v) = edit.track {
        tags.set_track_number(v);
    }
    if let Some(v) = edit.track_total {
        tags.set_track_total(v);
    }
    if let Some(v) = edit.disc {
        tags.set_disc_number(v);
    }
    if let Some(v) = edit.disc_total {
        tags.set_disc_total(v);
    }
    if let Some(v) = edit.year {
        tags.set_year(v);
    }
    match &edit.cover {
        None => {}
        Some(Some(jpeg)) => tags.set_picture(Picture::front_cover(jpeg.clone())),
        Some(None) => tags.remove_pictures(PictureType::FrontCover),
    }
}

/// What every one of the files agrees on (no files: nothing shared).
pub fn shared(all: &[Fields]) -> Shared {
    fn agreed<T: Clone + PartialEq>(all: &[Fields], f: impl Fn(&Fields) -> &Option<T>) -> Option<Option<T>> {
        let first = f(all.first()?);
        all.iter().all(|x| f(x) == first).then(|| first.clone())
    }
    Shared {
        album: agreed(all, |f| &f.album),
        album_artist: agreed(all, |f| &f.album_artist),
        genre: agreed(all, |f| &f.genre),
        year: agreed(all, |f| &f.year),
    }
}

/// A track or disc number field's text: trimmed, empty = none, otherwise digits only and above zero (anything else
/// is refused at the field).
pub fn parse_number(text: &str) -> Result<Option<u32>, ()> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(());
    }
    match text.parse::<u32>() {
        Ok(0) | Err(_) => Err(()),
        Ok(n) => Ok(Some(n)),
    }
}

/// A text field's edit: trimmed; what it was (none counting as empty) = untouched, empty = removed.
pub fn text_edit(old: &Option<String>, typed: &str) -> Option<Option<String>> {
    let typed = typed.trim();
    if typed == old.as_deref().unwrap_or("").trim() {
        return None;
    }
    Some((!typed.is_empty()).then(|| typed.to_string()))
}

/// Whether the track's format is one whose tags Tını writes (FLAC, MP3, MP4/M4A, Ogg Vorbis/Opus, WAV, AIFF), by
/// its extension, else its MIME type: the lists' cheap check (opening the file decides).
pub fn may_edit(track: &Track) -> bool {
    let ext = track.name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    match ext.as_deref() {
        Some("flac" | "mp3" | "m4a" | "m4b" | "mp4" | "ogg" | "oga" | "opus" | "wav" | "aif" | "aiff" | "aifc") => true,
        Some(_) => false,
        None => matches!(
            track.mime.to_ascii_lowercase().as_str(),
            "audio/flac"
                | "audio/x-flac"
                | "audio/mpeg"
                | "audio/mp4"
                | "audio/x-m4a"
                | "audio/ogg"
                | "audio/opus"
                | "audio/vorbis"
                | "audio/wav"
                | "audio/x-wav"
                | "audio/aiff"
                | "audio/x-aiff"
        ),
    }
}
