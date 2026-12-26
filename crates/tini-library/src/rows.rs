use crate::Track;

/// Fields per row, in `Track`'s declaration order.
pub const ROW_FIELDS: usize = 19;

/// Parses the rows Kotlin reads from MediaStore: one track per line, tab-separated, empty = unknown.
/// Lines that do not have exactly `ROW_FIELDS` fields or whose id/uri is missing are skipped.
pub fn tracks_from_rows(text: &str) -> Vec<Track> {
    text.lines().filter_map(parse_row).collect()
}

fn parse_row(line: &str) -> Option<Track> {
    let f: Vec<&str> = line.trim_end_matches('\r').split('\t').collect();
    if f.len() != ROW_FIELDS {
        return None;
    }
    let id: i64 = num(f[0]);
    if id <= 0 || f[1].trim().is_empty() {
        return None;
    }
    let name = f[3].to_string();
    let title = match f[7].trim() {
        "" => stem(&name).to_string(),
        t => t.to_string(),
    };
    let raw_track: u32 = num(f[12]);
    let disc_field: u32 = num(f[13]);
    Some(Track {
        id,
        uri: f[1].to_string(),
        path: f[2].to_string(),
        name,
        mime: f[4].to_string(),
        size: num(f[5]),
        date_added: num(f[6]),
        title,
        artist: text_opt(f[8]),
        album: text_opt(f[9]),
        album_id: num(f[10]),
        album_artist: text_opt(f[11]),
        track: raw_track % 1000,
        disc: if disc_field != 0 { disc_field } else { raw_track / 1000 },
        duration_ms: num(f[14]),
        year: num(f[15]),
        sample_rate: num(f[16]),
        bits_per_sample: num(f[17]),
        bitrate: num(f[18]),
    })
}

/// A number, or 0 when empty or not a number.
fn num<T: std::str::FromStr + Default>(s: &str) -> T {
    s.trim().parse().unwrap_or_default()
}

/// Empty and MediaStore's `<unknown>` mean the tag is missing.
fn text_opt(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() || t == "<unknown>" { None } else { Some(t.to_string()) }
}

fn stem(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(f: [&str; ROW_FIELDS]) -> String {
        f.join("\t")
    }

    fn full() -> [&'static str; ROW_FIELDS] {
        [
            "42",
            "content://media/external/audio/media/42",
            "Music/Album/01 Song.flac",
            "01 Song.flac",
            "audio/flac",
            "31457280",
            "1700000000000",
            "Song",
            "Artist",
            "Album",
            "7",
            "Album Artist",
            "2005",
            "",
            "215000",
            "1999",
            "44100",
            "16",
            "900000",
        ]
    }

    #[test]
    fn parses_a_full_row() {
        let t = tracks_from_rows(&row(full()));
        assert_eq!(t.len(), 1);
        let t = &t[0];
        assert_eq!(t.id, 42);
        assert_eq!(t.uri, "content://media/external/audio/media/42");
        assert_eq!(t.path, "Music/Album/01 Song.flac");
        assert_eq!(t.name, "01 Song.flac");
        assert_eq!(t.mime, "audio/flac");
        assert_eq!(t.size, 31457280);
        assert_eq!(t.date_added, 1700000000000);
        assert_eq!(t.title, "Song");
        assert_eq!(t.artist.as_deref(), Some("Artist"));
        assert_eq!(t.album.as_deref(), Some("Album"));
        assert_eq!(t.album_id, 7);
        assert_eq!(t.album_artist.as_deref(), Some("Album Artist"));
        assert_eq!(t.track, 5);
        assert_eq!(t.disc, 2);
        assert_eq!(t.duration_ms, 215000);
        assert_eq!(t.year, 1999);
        assert_eq!(t.sample_rate, 44100);
        assert_eq!(t.bits_per_sample, 16);
        assert_eq!(t.bitrate, 900000);
    }

    #[test]
    fn rows_survive_missing_and_odd_tags() {
        let mut f = full();
        f[7] = "";
        f[8] = "";
        f[9] = "";
        f[11] = "<unknown>";
        f[14] = "abc";
        f[15] = "x";
        let t = &tracks_from_rows(&row(f))[0];
        assert_eq!(t.artist, None);
        assert_eq!(t.album, None);
        assert_eq!(t.album_artist, None);
        assert_eq!(t.title, "01 Song");
        assert_eq!(t.duration_ms, 0);
        assert_eq!(t.year, 0);

        let mut f = full();
        f[8] = "<unknown>";
        assert_eq!(tracks_from_rows(&row(f))[0].artist, None);

        let short = full()[..18].join("\t");
        let text = format!("{short}\n{}\n", row(full()));
        assert_eq!(tracks_from_rows(&text).len(), 1);

        let long = "x".repeat(2000);
        let mut f = full();
        f[7] = &long;
        assert_eq!(tracks_from_rows(&row(f))[0].title.len(), 2000);

        assert!(tracks_from_rows("").is_empty());
        assert!(tracks_from_rows("\n\n").is_empty());
    }

    #[test]
    fn rows_without_id_or_uri_are_skipped() {
        for (i, v) in [(0, ""), (0, "abc"), (0, "0"), (0, "-3"), (1, ""), (1, "  ")] {
            let mut f = full();
            f[i] = v;
            assert!(tracks_from_rows(&row(f)).is_empty(), "field {i} = {v:?}");
        }
        let mut f = full();
        f[7] = "  ";
        f[8] = " Artist ";
        let t = &tracks_from_rows(&row(f))[0];
        assert_eq!(t.title, "01 Song");
        assert_eq!(t.artist.as_deref(), Some("Artist"));
    }

    #[test]
    fn track_and_disc_split() {
        let mut f = full();
        f[12] = "2005";
        f[13] = "";
        let t = &tracks_from_rows(&row(f))[0];
        assert_eq!((t.disc, t.track), (2, 5));
        f[12] = "7";
        let t = &tracks_from_rows(&row(f))[0];
        assert_eq!((t.disc, t.track), (0, 7));
        // an explicit DISC_NUMBER overrides the split; zero does not
        f[12] = "2005";
        f[13] = "3";
        assert_eq!(tracks_from_rows(&row(f))[0].disc, 3);
        f[13] = "0";
        assert_eq!(tracks_from_rows(&row(f))[0].disc, 2);
    }
}
