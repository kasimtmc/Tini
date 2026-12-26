//! The tags model: a file's fields read, an edit applied (only its touched fields), what an album's files share, and
//! the editor's text rules — over KompozR's audio tags and its samples (`tests/data`).

use std::path::{Path, PathBuf};

use kompoz::audio_tags::{AudioTags, PictureType, SaveOutcome};
use tini::tags::{self, Edit, Fields};
use tini_library::Track;

/// A sample copied into a fresh folder of one test.
fn sample(name: &str, test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tini-tags-test-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let to = dir.join(name);
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name), &to).unwrap();
    to
}

fn edited(path: &Path, edit: &Edit) -> SaveOutcome {
    let mut t = AudioTags::read(path).unwrap();
    tags::apply(&mut t, edit);
    t.save(path).unwrap()
}

fn fields(path: &Path) -> (Fields, Option<Vec<u8>>) {
    tags::read_fields(&AudioTags::read(path).unwrap())
}

/// A JPEG's header as the picker gives it (already scaled: 1000 × 500 from a 2000 × 1000 picture): SOI, JFIF,
/// a baseline frame of that size, EOI.
fn jpeg() -> Vec<u8> {
    let mut b = vec![0xFF, 0xD8];
    b.extend([0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0]);
    b.extend([0xFF, 0xC0, 0x00, 0x0B, 8, 0x01, 0xF4, 0x03, 0xE8, 1, 1, 0x11, 0]);
    b.extend([0xFF, 0xD9]);
    b
}

#[test]
fn round_trip_title_on_flac_mp3_m4a() {
    for name in ["tone.flac", "tone-v24.mp3", "tone.m4a"] {
        let path = sample(name, &format!("round-trip-{name}"));
        let (before, _) = fields(&path);
        assert!(before.artist.is_some(), "{name}");
        let outcome = edited(&path, &Edit { title: Some(Some("Yeni".into())), ..Edit::default() });
        assert_ne!(outcome, SaveOutcome::Unchanged, "{name}");
        let (after, _) = fields(&path);
        assert_eq!(after.title.as_deref(), Some("Yeni"), "{name}");
        assert_eq!(after, Fields { title: Some("Yeni".into()), ..before }, "{name}");
    }
}

#[test]
fn read_fields_reads_every_field() {
    let path = sample("tone.flac", "read-fields");
    let (f, cover) = fields(&path);
    assert_eq!(
        f,
        Fields {
            title: Some("Şarkı Türkçe".into()),
            artist: Some("Işıl Ğüneş".into()),
            album: Some("Çağ".into()),
            album_artist: Some("Öykü".into()),
            genre: Some("Türk Sanat Müziği".into()),
            track: Some(3),
            track_total: Some(12),
            disc: Some(1),
            disc_total: Some(2),
            year: Some(1987),
        }
    );
    assert!(cover.is_some_and(|c| !c.is_empty()));
}

#[test]
fn untouched_fields_not_written() {
    for name in ["tone.flac", "tone-v24.mp3", "tone.m4a"] {
        let path = sample(name, &format!("untouched-{name}"));
        let before = std::fs::read(&path).unwrap();
        assert_eq!(edited(&path, &Edit::default()), SaveOutcome::Unchanged, "{name}");
        assert_eq!(std::fs::read(&path).unwrap(), before, "{name}");
    }
}

#[test]
fn touched_fields_only_are_set() {
    let path = sample("tone.flac", "touched-only");
    let (before, _) = fields(&path);
    edited(&path, &Edit { genre: Some(Some("Pop".into())), track: Some(Some(5)), year: Some(Some(2001)), ..Edit::default() });
    let (after, _) = fields(&path);
    assert_eq!(after, Fields { genre: Some("Pop".into()), track: Some(5), year: Some(2001), ..before });
}

#[test]
fn cleared_field_is_removed() {
    for name in ["tone.flac", "tone-v24.mp3", "tone.m4a"] {
        let path = sample(name, &format!("cleared-{name}"));
        let (before, _) = fields(&path);
        edited(&path, &Edit { genre: Some(None), album_artist: Some(None), disc: Some(None), ..Edit::default() });
        let (after, _) = fields(&path);
        assert_eq!(after.genre, None, "{name}");
        assert_eq!(after.album_artist, None, "{name}");
        assert_eq!(after.disc, None, "{name}");
        assert_eq!(after.title, before.title, "{name}");
        // (removed, not written empty)
        let raw = AudioTags::read(&path).unwrap();
        assert!(raw.get_all(kompoz::audio_tags::TagKey::Genre).is_empty(), "{name}");
    }
}

#[test]
fn cover_set_and_removed() {
    for name in ["tone.flac", "tone-v24.mp3", "tone.m4a"] {
        let path = sample(name, &format!("cover-{name}"));
        edited(&path, &Edit { cover: Some(Some(jpeg())), ..Edit::default() });
        let t = AudioTags::read(&path).unwrap();
        let front: Vec<_> = t.pictures().into_iter().filter(|p| p.picture_type == PictureType::FrontCover).collect();
        assert_eq!(front.len(), 1, "{name}");
        assert_eq!(front[0].mime_type, "image/jpeg", "{name}");
        assert_eq!(front[0].data, jpeg(), "{name}");
        assert_eq!(tags::read_fields(&t).1, Some(jpeg()), "{name}");

        edited(&path, &Edit { cover: Some(None), ..Edit::default() });
        let t = AudioTags::read(&path).unwrap();
        assert!(t.pictures().iter().all(|p| p.picture_type != PictureType::FrontCover), "{name}");
        assert_eq!(tags::read_fields(&t).1, None, "{name}");
    }
}

#[test]
fn shared_marks_differing_fields() {
    let a = Fields { album: Some("A".into()), genre: Some("Pop".into()), year: Some(1990), ..Fields::default() };
    let b = Fields { album: Some("A".into()), genre: Some("Rock".into()), year: Some(1990), ..Fields::default() };
    let s = tags::shared(&[a, b]);
    assert_eq!(s.album, Some(Some("A".into())));
    assert_eq!(s.genre, None);
    assert_eq!(s.year, Some(Some(1990)));
    // (every file without one agrees: none)
    assert_eq!(s.album_artist, Some(None));
}

#[test]
fn parse_number_rules() {
    assert_eq!(tags::parse_number(""), Ok(None));
    assert_eq!(tags::parse_number("   "), Ok(None));
    assert_eq!(tags::parse_number("7"), Ok(Some(7)));
    assert_eq!(tags::parse_number(" 3 "), Ok(Some(3)));
    assert_eq!(tags::parse_number("0"), Err(()));
    assert_eq!(tags::parse_number("x"), Err(()));
    assert_eq!(tags::parse_number("-2"), Err(()));
    assert_eq!(tags::parse_number("+2"), Err(()));
    assert_eq!(tags::parse_number("3/12"), Err(()));
    assert_eq!(tags::parse_number("99999999999"), Err(()));
}

#[test]
fn text_edit_rules() {
    let old = Some("Pop".to_string());
    assert_eq!(tags::text_edit(&old, "Pop"), None);
    assert_eq!(tags::text_edit(&old, "  Pop "), None);
    assert_eq!(tags::text_edit(&old, "Rock"), Some(Some("Rock".into())));
    assert_eq!(tags::text_edit(&old, " Rock "), Some(Some("Rock".into())));
    assert_eq!(tags::text_edit(&old, ""), Some(None));
    assert_eq!(tags::text_edit(&old, "  "), Some(None));
    assert_eq!(tags::text_edit(&None, ""), None);
    assert_eq!(tags::text_edit(&None, "Caz"), Some(Some("Caz".into())));
}

fn track(name: &str, mime: &str) -> Track {
    Track { name: name.into(), path: format!("Music/{name}"), mime: mime.into(), ..Track::default() }
}

#[test]
fn may_edit_by_format() {
    assert!(tags::may_edit(&track("a.flac", "audio/flac")));
    assert!(!tags::may_edit(&track("a.mka", "audio/x-matroska")));
    assert!(tags::may_edit(&track("a.mp3", "audio/mpeg")));
    assert!(tags::may_edit(&track("a.ogg", "audio/ogg")));
    assert!(tags::may_edit(&track("a.opus", "audio/ogg")));
    assert!(tags::may_edit(&track("a.m4a", "audio/mp4")));
    assert!(tags::may_edit(&track("a.wav", "audio/x-wav")));
    assert!(tags::may_edit(&track("a.aiff", "audio/x-aiff")));
    assert!(!tags::may_edit(&track("a.wv", "audio/x-wavpack")));
    assert!(!tags::may_edit(&track("a.dsf", "audio/x-dsf")));
    // (a name without an extension: its MIME type decides)
    assert!(tags::may_edit(&track("a", "audio/flac")));
    assert!(!tags::may_edit(&track("a", "audio/x-matroska")));
}
