//! The library as lists: artists, albums, tracks, folders, and search.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use crate::text::{fold, sort_key};
use crate::track::Track;

#[derive(Debug, Clone, PartialEq)]
pub struct Artist {
    /// `None` is "Unknown artist".
    pub name: Option<String>,
    pub album_count: usize,
    pub track_ids: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Album {
    pub id: i64,
    /// `None` is "Unknown album".
    pub title: Option<String>,
    pub artist: Option<String>,
    /// 0 = unknown.
    pub year: u32,
    pub track_ids: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Folder {
    /// The tracks' path without the file name and without a trailing `/`; empty at the root.
    pub path: String,
    pub track_ids: Vec<i64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SearchResult {
    pub artists: Vec<Artist>,
    pub albums: Vec<Album>,
    pub tracks: Vec<i64>,
}

/// All tracks and the views over them. Plain data, so it can be shared behind an `Arc`.
///
/// The search keys of the tracks are folded once, when it is made; the sorted lists (artists, albums, tracks by
/// title) and their keys once, when first asked for. A search goes over those, without folding or sorting the
/// library again. (`tracks` is read only once it is made: the keys follow it.)
#[derive(Debug, Clone, Default)]
pub struct Library {
    pub tracks: Vec<Track>,
    index: HashMap<i64, usize>,
    /// Lowercased path -> id (shared storage ignores case).
    paths: HashMap<String, i64>,
    /// Each track's folded fields, in the order of `tracks`.
    keys: Vec<TrackKeys>,
    sorted: OnceLock<Sorted>,
}

/// A track's fields as search compares them ([`fold`]ed).
#[derive(Debug, Clone, Default)]
struct TrackKeys {
    title: String,
    artist: Option<String>,
    album_artist: Option<String>,
    album: Option<String>,
}

/// The lists sorted once, with the folded names search compares.
#[derive(Debug, Clone, Default)]
struct Sorted {
    artists: Vec<Artist>,
    /// Each artist's folded name (`None`: the unknown artist).
    artist_keys: Vec<Option<String>>,
    albums: Vec<Album>,
    /// Each album's folded title and artist.
    album_keys: Vec<(Option<String>, Option<String>)>,
    /// Places in `tracks`, by title.
    by_title: Vec<usize>,
}

fn non_empty(s: &Option<String>) -> Option<&String> {
    s.as_ref().filter(|s| !s.is_empty())
}

/// The artist a track is filed under: album artist, else artist.
fn artist_of(t: &Track) -> Option<&String> {
    non_empty(&t.album_artist).or_else(|| non_empty(&t.artist))
}

fn folder_of(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

impl Library {
    pub fn new(tracks: Vec<Track>) -> Library {
        let index = tracks.iter().enumerate().map(|(i, t)| (t.id, i)).collect();
        let mut paths = HashMap::new();
        for t in &tracks {
            paths.entry(t.path.to_lowercase()).or_insert(t.id);
        }
        let folded = |s: &Option<String>| s.as_deref().map(fold);
        let keys = tracks
            .iter()
            .map(|t| TrackKeys {
                title: fold(&t.title),
                artist: folded(&t.artist),
                album_artist: folded(&t.album_artist),
                album: folded(&t.album),
            })
            .collect();
        Library { tracks, index, paths, keys, sorted: OnceLock::new() }
    }

    /// The id of the track at `path`, ignoring case.
    pub fn by_path(&self, path: &str) -> Option<i64> {
        self.paths.get(&path.to_lowercase()).copied()
    }

    /// The sorted lists, made on first use.
    fn sorted(&self) -> &Sorted {
        self.sorted.get_or_init(|| {
            let artists = self.group_artists();
            let albums = self.group_albums();
            let artist_keys = artists.iter().map(|a| a.name.as_deref().map(fold)).collect();
            let album_keys =
                albums.iter().map(|a| (a.title.as_deref().map(fold), a.artist.as_deref().map(fold))).collect();
            let mut by_title: Vec<usize> = (0..self.tracks.len()).collect();
            by_title.sort_by_cached_key(|&i| (sort_key(&self.tracks[i].title), self.tracks[i].id));
            Sorted { artists, artist_keys, albums, album_keys, by_title }
        })
    }

    pub fn get(&self, id: i64) -> Option<&Track> {
        self.index.get(&id).map(|&i| &self.tracks[i])
    }

    /// Ids of `tracks` sorted by title.
    fn by_title(mut tracks: Vec<&Track>) -> Vec<i64> {
        tracks.sort_by_cached_key(|t| (sort_key(&t.title), t.id));
        tracks.into_iter().map(|t| t.id).collect()
    }

    /// By album artist, else artist. Unknown last.
    pub fn artists(&self) -> Vec<Artist> {
        self.sorted().artists.clone()
    }

    fn group_artists(&self) -> Vec<Artist> {
        let mut groups: Vec<(Option<String>, Vec<&Track>)> = Vec::new();
        let mut slot: HashMap<Option<&String>, usize> = HashMap::new();
        for t in &self.tracks {
            let key = artist_of(t);
            let i = *slot.entry(key).or_insert_with(|| {
                groups.push((key.cloned(), Vec::new()));
                groups.len() - 1
            });
            groups[i].1.push(t);
        }
        let mut out: Vec<Artist> = groups
            .into_iter()
            .map(|(name, tracks)| Artist {
                name,
                album_count: tracks.iter().map(|t| t.album_id).collect::<HashSet<_>>().len(),
                track_ids: Self::by_title(tracks),
            })
            .collect();
        out.sort_by_cached_key(|a| (a.name.is_none(), a.name.as_deref().map(sort_key)));
        out
    }

    /// By album id, sorted by title. Unknown last.
    pub fn albums(&self) -> Vec<Album> {
        self.sorted().albums.clone()
    }

    fn group_albums(&self) -> Vec<Album> {
        let mut order: Vec<i64> = Vec::new();
        let mut groups: HashMap<i64, Vec<&Track>> = HashMap::new();
        for t in &self.tracks {
            groups
                .entry(t.album_id)
                .or_insert_with(|| {
                    order.push(t.album_id);
                    Vec::new()
                })
                .push(t);
        }
        let mut out: Vec<Album> = order
            .into_iter()
            .map(|id| {
                let tracks = groups.remove(&id).unwrap_or_default();
                Album {
                    id,
                    title: tracks.iter().find_map(|t| non_empty(&t.album)).cloned(),
                    artist: tracks.iter().find_map(|t| artist_of(t)).cloned(),
                    year: tracks.iter().map(|t| t.year).find(|&y| y > 0).unwrap_or(0),
                    track_ids: Self::in_album_order(tracks),
                }
            })
            .collect();
        // (unknown last: `None` sorts after every `Some` key)
        out.sort_by_cached_key(|a| (a.title.is_none(), a.title.as_deref().map(sort_key), a.id));
        out
    }

    /// Ids of one album's `tracks` by disc, track number, then title.
    fn in_album_order(mut tracks: Vec<&Track>) -> Vec<i64> {
        tracks.sort_by_cached_key(|t| (t.disc, t.track, sort_key(&t.title), t.id));
        tracks.into_iter().map(|t| t.id).collect()
    }

    /// By folder path.
    pub fn folders(&self) -> Vec<Folder> {
        let mut groups: HashMap<&str, Vec<&Track>> = HashMap::new();
        for t in &self.tracks {
            groups.entry(folder_of(&t.path)).or_default().push(t);
        }
        let mut out: Vec<Folder> = groups
            .into_iter()
            .map(|(path, tracks)| Folder { path: path.to_string(), track_ids: Self::by_title(tracks) })
            .collect();
        out.sort_by_cached_key(|f| sort_key(&f.path));
        out
    }

    /// Every track id, by title.
    pub fn tracks_sorted(&self) -> Vec<i64> {
        self.sorted().by_title.iter().map(|&i| self.tracks[i].id).collect()
    }

    /// One album's tracks by disc, track number, then title.
    pub fn album_tracks(&self, album_id: i64) -> Vec<i64> {
        Self::in_album_order(self.tracks.iter().filter(|t| t.album_id == album_id).collect())
    }

    /// Case- and accent-insensitive substring search. Tracks match on title, artist or
    /// album; albums on title or artist; artists on name. Each in its list's order (tracks by title).
    pub fn search(&self, query: &str) -> SearchResult {
        let q = fold(query.trim());
        if q.is_empty() {
            return SearchResult::default();
        }
        let hit = |s: &Option<String>| s.as_ref().is_some_and(|s| s.contains(&q));
        let sorted = self.sorted();
        let tracks = sorted
            .by_title
            .iter()
            .filter(|&&i| {
                let k = &self.keys[i];
                k.title.contains(&q) || hit(&k.artist) || hit(&k.album_artist) || hit(&k.album)
            })
            .map(|&i| self.tracks[i].id)
            .collect();
        let artists = sorted
            .artists
            .iter()
            .zip(&sorted.artist_keys)
            .filter(|(_, k)| hit(k))
            .map(|(a, _)| a.clone())
            .collect();
        let albums = sorted
            .albums
            .iter()
            .zip(&sorted.album_keys)
            .filter(|(_, (title, artist))| hit(title) || hit(artist))
            .map(|(a, _)| a.clone())
            .collect();
        SearchResult { artists, albums, tracks }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(id: i64, title: &str, artist: Option<&str>, album: Option<&str>, album_id: i64) -> Track {
        Track {
            id,
            title: title.into(),
            artist: artist.map(Into::into),
            album: album.map(Into::into),
            album_id,
            path: format!("Music/{id}.mp3"),
            ..Track::default()
        }
    }

    fn titles(lib: &Library, ids: &[i64]) -> Vec<String> {
        ids.iter().map(|&i| lib.get(i).unwrap().title.clone()).collect()
    }

    #[test]
    fn artists_use_album_artist_first() {
        let mut tracks = vec![
            t(1, "a", Some("X"), Some("Hits"), 5),
            t(2, "b", Some("Y"), Some("Hits"), 5),
            t(3, "c", Some("Z"), Some("Hits"), 5),
        ];
        for tr in &mut tracks {
            tr.album_artist = Some("Various".into());
        }
        let artists = Library::new(tracks).artists();
        assert_eq!(artists.len(), 1);
        assert_eq!(artists[0].name.as_deref(), Some("Various"));
        assert_eq!(artists[0].album_count, 1);
        assert_eq!(artists[0].track_ids.len(), 3);
    }

    #[test]
    fn album_tracks_follow_disc_then_track() {
        let mut tracks = vec![
            t(1, "d2t1", None, Some("A"), 1),
            t(2, "d1t2", None, Some("A"), 1),
            t(3, "d1t1", None, Some("A"), 1),
            t(4, "other", None, Some("B"), 2),
        ];
        (tracks[0].disc, tracks[0].track) = (2, 1);
        (tracks[1].disc, tracks[1].track) = (1, 2);
        (tracks[2].disc, tracks[2].track) = (1, 1);
        let lib = Library::new(tracks);
        assert_eq!(lib.album_tracks(1), [3, 2, 1]);
        assert_eq!(lib.albums().iter().find(|a| a.id == 1).unwrap().track_ids, [3, 2, 1]);
    }

    #[test]
    fn unknowns_sort_last() {
        let lib = Library::new(vec![
            t(1, "a", None, None, 9),
            t(2, "b", Some("Zeki"), Some("Zzz"), 1),
            t(3, "c", Some("Ali"), Some("Aaa"), 2),
        ]);
        let artists: Vec<_> = lib.artists().into_iter().map(|a| a.name).collect();
        assert_eq!(artists, [Some("Ali".to_string()), Some("Zeki".to_string()), None]);
        let albums: Vec<_> = lib.albums().into_iter().map(|a| a.title).collect();
        assert_eq!(albums, [Some("Aaa".to_string()), Some("Zzz".to_string()), None]);
    }

    #[test]
    fn search_is_turkish_case_insensitive() {
        let lib = Library::new(vec![
            t(1, "Ilık Rüzgar", None, None, 1),
            t(2, "İstanbul", None, None, 1),
            t(3, "ılık", None, None, 1),
        ]);
        let mut found = lib.search("ılık").tracks;
        found.sort();
        assert_eq!(found, [1, 3]);
        assert_eq!(lib.search("ISTANBUL").tracks, [2]);
        assert_eq!(lib.search("istanbul").tracks, [2]);
        assert_eq!(lib.search("rüzgar").tracks, [1]);
        assert_eq!(lib.search("ruzgar").tracks, [1]);
        assert!(lib.search("  ").tracks.is_empty());
    }

    #[test]
    fn search_covers_artist_and_album() {
        let lib = Library::new(vec![t(1, "x", Some("Sezen Aksu"), Some("Gülümse"), 4)]);
        let r = lib.search("GULUMSE");
        assert_eq!((r.tracks.len(), r.albums.len(), r.artists.len()), (1, 1, 0));
        let r = lib.search("sezen");
        assert_eq!((r.tracks.len(), r.albums.len(), r.artists.len()), (1, 1, 1));
    }

    #[test]
    fn sort_keeps_turkish_letters_near_base() {
        let lib = Library::new(
            ["Zeki", "Çiçek", "Can", "Şarkı", "Su"]
                .iter()
                .enumerate()
                .map(|(i, n)| t(i as i64, n, None, None, 0))
                .collect(),
        );
        assert_eq!(titles(&lib, &lib.tracks_sorted()), ["Can", "Çiçek", "Su", "Şarkı", "Zeki"]);
    }

    #[test]
    fn folders_from_relative_paths() {
        let mut tracks = vec![
            t(1, "a", None, None, 0),
            t(2, "b", None, None, 0),
            t(3, "c", None, None, 0),
        ];
        tracks[0].path = "Music/Rock/a.mp3".into();
        tracks[1].path = "Music/Rock/b.mp3".into();
        tracks[2].path = "Download/c.mp3".into();
        let folders = Library::new(tracks).folders();
        assert_eq!(folders.len(), 2);
        assert_eq!(folders[0].path, "Download");
        assert_eq!(folders[1].path, "Music/Rock");
        assert_eq!(folders[1].track_ids, [1, 2]);
    }

    #[test]
    fn twenty_thousand_tracks_group_quickly() {
        // 2 000 albums of 10 tracks, 500 artists: the size of a big phone library.
        let tracks: Vec<Track> = (1..=20_000)
            .map(|id| {
                let album = id / 10;
                let mut tr = t(
                    id,
                    &format!("Şarkı {id}"),
                    Some(&format!("Sanatçı {}", album % 500)),
                    Some(&format!("Albüm {album}")),
                    album,
                );
                (tr.disc, tr.track, tr.path) = (1, (id % 10) as u32, format!("Music/{}/{id}.flac", album % 300));
                tr
            })
            .collect();
        let started = std::time::Instant::now();
        let lib = Library::new(tracks);
        let albums = lib.albums();
        let artists = lib.artists();
        let took = started.elapsed();
        assert_eq!(albums.len(), 2_001);
        assert_eq!(artists.len(), 500);
        assert_eq!(albums.iter().map(|a| a.track_ids.len()).sum::<usize>(), 20_000);
        // (well under a second when optimised; a debug build is several times slower)
        let bound = if cfg!(debug_assertions) { std::time::Duration::from_secs(3) } else { std::time::Duration::from_secs(1) };
        assert!(took < bound, "grouping 20 000 tracks took {took:?}");
    }

    #[test]
    fn searching_twenty_thousand_tracks_is_quick() {
        let tracks: Vec<Track> = (1..=20_000)
            .map(|id| {
                let album = id / 10;
                t(id, &format!("Şarkı {id}"), Some(&format!("Sanatçı {}", album % 500)), Some(&format!("Albüm {album}")), album)
            })
            .collect();
        let lib = Library::new(tracks);
        // (the first search may build what the others share)
        assert_eq!(lib.search("şarkı 19999").tracks, [19_999]);
        let started = std::time::Instant::now();
        for q in ["s", "sa", "san", "sana", "sanat", "sanatc", "sanatci", "sanatci 4", "sanatci 49", "sanatci 499"].repeat(5) {
            let r = lib.search(q);
            assert!(!r.tracks.is_empty() && !r.artists.is_empty(), "{q}");
        }
        let took = started.elapsed();
        // (a keystroke each: 50 of them, well under a frame each)
        let bound = if cfg!(debug_assertions) { std::time::Duration::from_secs(2) } else { std::time::Duration::from_millis(300) };
        assert!(took < bound, "50 searches of 20 000 tracks took {took:?}");
        // The same results as before: tracks by title, artists and albums in their lists' order.
        let r = lib.search("sanatçı 499");
        assert_eq!(r.artists.len(), 1);
        assert_eq!(r.albums.len(), 4);
        assert_eq!(r.tracks.len(), 40);
        assert_eq!(r.tracks, Library::by_title(r.tracks.iter().map(|&i| lib.get(i).unwrap()).collect()));
    }

    #[test]
    fn by_path_ignores_case() {
        let lib = Library::new(vec![Track { id: 7, path: "Music/Album/01.flac".into(), ..Track::default() }]);
        assert_eq!(lib.by_path("music/album/01.FLAC"), Some(7));
        assert_eq!(lib.by_path("Music/x.mp3"), None);
    }
}
