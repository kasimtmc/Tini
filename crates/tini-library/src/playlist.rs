//! M3U playlists: read, edited and written back keeping every line Tını doesn't understand.

use crate::track::Track;

/// The folder the playlist files live in.
pub const PLAYLIST_DIR: &str = "Music/Playlists";

/// The folder Tını's own list pictures live in (library-relative).
pub const COVER_DIR: &str = "Pictures/Tını/Listeler";

/// Android's storage roots: an absolute entry under one of them is a library path (the desktop's root is `/`, its
/// library paths being the files' absolute paths without their leading `/`).
pub const ANDROID_ROOTS: [&str; 2] = ["/storage/emulated/0/", "/sdcard/"];

/// A playlist file: the lines before the first entry, the entries, the lines after the last one.
#[derive(Clone, Debug, PartialEq)]
pub struct M3u {
    head: Vec<String>,
    items: Vec<M3uItem>,
    tail: Vec<String>,
}

/// One path line with the `#` lines (`#EXTINF` included) between the previous path and it.
#[derive(Clone, Debug, PartialEq)]
pub struct M3uItem {
    pub before: Vec<String>,
    pub path: String,
}

impl M3uItem {
    /// The text after the first `,` of its last `#EXTINF:` line.
    pub fn label(&self) -> Option<&str> {
        let line = self
            .before
            .iter()
            .rev()
            .find(|l| l.starts_with("#EXTINF:"))?;
        line.split_once(',').map(|(_, label)| label)
    }
}

impl Default for M3u {
    fn default() -> M3u {
        M3u::new()
    }
}

impl M3u {
    pub fn new() -> M3u {
        M3u {
            head: vec!["#EXTM3U".into()],
            items: Vec::new(),
            tail: Vec::new(),
        }
    }

    pub fn parse(text: &str) -> M3u {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut head = Vec::new();
        let mut items = Vec::new();
        let mut pending: Vec<String> = Vec::new();
        let mut in_head = true;
        for line in text.lines() {
            let line = line.trim_end_matches('\r');
            if line.trim().is_empty() {
                continue;
            }
            if line.starts_with('#') {
                if in_head && !line.starts_with("#EXTINF") {
                    head.push(line.to_string());
                } else {
                    in_head = false;
                    pending.push(line.to_string());
                }
            } else {
                in_head = false;
                items.push(M3uItem {
                    before: std::mem::take(&mut pending),
                    path: line.to_string(),
                });
            }
        }
        M3u {
            head,
            items,
            tail: pending,
        }
    }

    /// The value of the first `#EXTIMG:` line of the header, trimmed.
    pub fn image(&self) -> Option<&str> {
        self.head
            .iter()
            .find_map(|l| l.strip_prefix("#EXTIMG:"))
            .map(str::trim)
            .filter(|p| !p.is_empty())
    }

    /// Sets the picture line: replaced in place (a repeated one dropped), added after `#EXTM3U` when absent,
    /// removed for `None`.
    pub fn set_image(&mut self, path: Option<String>) {
        let at = self.head.iter().position(|l| l.starts_with("#EXTIMG:"));
        let line = path.map(|p| format!("#EXTIMG:{}", one_line(&p)));
        let first = at.unwrap_or_else(|| usize::from(self.head.first().is_some_and(|l| l.starts_with("#EXTM3U"))));
        self.head.retain(|l| !l.starts_with("#EXTIMG:"));
        if let Some(line) = line {
            let i = first.min(self.head.len());
            self.head.insert(i, line);
        }
    }

    pub fn items(&self) -> &[M3uItem] {
        &self.items
    }

    /// Adds an entry at the end, with an `#EXTINF:<secs>,<label>` line when `info` is given.
    pub fn push(&mut self, path: String, info: Option<(u64, String)>) {
        let before = info
            .map(|(secs, label)| format!("#EXTINF:{secs},{}", one_line(&label)))
            .into_iter()
            .collect();
        self.items.push(M3uItem { before, path });
    }

    pub fn remove(&mut self, i: usize) -> Option<M3uItem> {
        (i < self.items.len()).then(|| self.items.remove(i))
    }

    /// Moves the entry at `from` so it ends at `to`; out of range does nothing.
    pub fn move_item(&mut self, from: usize, to: usize) {
        if from >= self.items.len() || to >= self.items.len() {
            return;
        }
        let item = self.items.remove(from);
        self.items.insert(to, item);
    }

    pub fn to_text(&self) -> String {
        let mut out = String::new();
        let lines = self
            .head
            .iter()
            .map(String::as_str)
            .chain(
                self.items
                    .iter()
                    .flat_map(|it| it.before.iter().chain([&it.path]).map(String::as_str)),
            )
            .chain(self.tail.iter().map(String::as_str));
        for line in lines {
            out.push_str(line);
            out.push('\n');
        }
        out
    }
}

/// The text with every control character (a line break too) turned into a space, so it stays on one line.
fn one_line(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// The file's text when it is UTF-8 (a leading BOM dropped), else `None`.
pub fn decode(bytes: &[u8]) -> Option<String> {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8(bytes.to_vec()).ok()
}

fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            if !hex.bytes().all(|h| h.is_ascii_hexdigit()) {
                return None;
            }
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Joins `base` and `rel` folding `.` and `..`; `None` when `..` climbs above the root.
fn fold_path(base: &str, rel: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for seg in base.split('/').chain(rel.split('/')) {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// The entry as a library path (`Music/Album/01.flac`), or `None` when it points outside the storage: an absolute
/// entry is one under one of `roots` (Android's [`ANDROID_ROOTS`], the desktop's `/`).
pub fn resolve(list_dir: &str, entry: &str, roots: &[&str]) -> Option<String> {
    let entry = entry.trim();
    if entry.is_empty() {
        return None;
    }
    let entry = match entry.strip_prefix("file://") {
        Some(url) => percent_decode(url)?,
        None => entry.to_string(),
    };
    let entry = entry.replace('\\', "/");
    for root in roots {
        if let Some(rest) = entry.strip_prefix(root) {
            return fold_path("", rest);
        }
    }
    if entry.starts_with('/') || entry.as_bytes().get(1) == Some(&b':') {
        return None;
    }
    let path = fold_path(list_dir, &entry)?;
    // An entry that is the list's own folder is no file.
    (Some(path.as_str()) != fold_path(list_dir, "").as_deref()).then_some(path)
}

/// The library `path` as written in a list that lives in `list_dir`.
pub fn relative(list_dir: &str, path: &str) -> String {
    let dir: Vec<&str> = list_dir.split('/').filter(|s| !s.is_empty()).collect();
    let target: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let common = dir.iter().zip(&target).take_while(|(a, b)| a == b).count();
    // The file name itself is never a folder to climb out of or to share.
    let common = common.min(target.len().saturating_sub(1));
    let mut parts: Vec<&str> = vec![".."; dir.len() - common];
    parts.extend(&target[common..]);
    parts.join("/")
}

/// The library `path` as an entry of a list in `list_dir`: relative to it ([`relative`]); on the desktop (`roots`
/// holding `/`) only when the file shares at least its first two folders with the list (the same home), else the
/// absolute path, which other players read as well.
pub fn entry_path(list_dir: &str, path: &str, roots: &[&str]) -> String {
    if roots.contains(&"/") {
        let dir = list_dir.split('/').filter(|s| !s.is_empty());
        let target: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        let folders = &target[..target.len().saturating_sub(1)];
        let common = dir.zip(folders).take_while(|(a, b)| a == *b).count();
        if common < 2 {
            return format!("/{}", target.join("/"));
        }
    }
    relative(list_dir, path)
}

/// `(seconds rounded down, "artist - title" or "title")` for an `#EXTINF` line.
pub fn extinf(t: &Track) -> (u64, String) {
    let label = match t.artist.as_deref().filter(|a| !a.is_empty()) {
        Some(artist) => format!("{artist} - {}", t.title),
        None => t.title.clone(),
    };
    (t.duration_ms / 1000, one_line(&label))
}

/// A valid file name for a list called `name`; `None` when the name is blank.
pub fn file_name(name: &str) -> Option<String> {
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>|".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let clean = clean.trim();
    (!clean.is_empty()).then(|| format!("{clean}.m3u8"))
}

/// The file name without `.m3u` / `.m3u8` (any case).
pub fn list_name(file: &str) -> &str {
    for ext in [".m3u8", ".m3u"] {
        if let Some(i) = file.len().checked_sub(ext.len()) {
            if file.is_char_boundary(i) && file[i..].eq_ignore_ascii_case(ext) {
                return &file[..i];
            }
        }
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Android's storage roots.
    const A: &[&str] = &ANDROID_ROOTS;
    /// The desktop's: the library paths are absolute ones.
    const D: &[&str] = &["/"];
    const HOME_LISTS: &str = "home/k/Music/Playlists";

    #[test]
    fn absolute_entry_round_trips() {
        let written = entry_path(HOME_LISTS, "mnt/disk/a.flac", D);
        assert_eq!(written, "/mnt/disk/a.flac");
        assert_eq!(resolve(HOME_LISTS, &written, D).as_deref(), Some("mnt/disk/a.flac"));
        // (another user's home shares one folder only: absolute too)
        assert_eq!(entry_path(HOME_LISTS, "home/o/x.mp3", D), "/home/o/x.mp3");
        assert_eq!(resolve(HOME_LISTS, "file:///mnt/disk/M%C3%BCzik.mp3", D).as_deref(), Some("mnt/disk/Müzik.mp3"));
        // (Android's roots aren't the desktop's: an absolute entry there is outside the phone's storage)
        assert_eq!(resolve(PLAYLIST_DIR, "/mnt/disk/a.flac", A), None);
    }

    #[test]
    fn relative_entry_for_home_tracks() {
        let written = entry_path(HOME_LISTS, "home/k/Music/A/1.flac", D);
        assert_eq!(written, "../A/1.flac");
        assert_eq!(resolve(HOME_LISTS, &written, D).as_deref(), Some("home/k/Music/A/1.flac"));
        assert_eq!(entry_path(HOME_LISTS, "home/k/Pictures/Tını/Listeler/Yol.jpg", D), "../../Pictures/Tını/Listeler/Yol.jpg");
        // (Android's lists always write relative paths)
        assert_eq!(entry_path(PLAYLIST_DIR, "Download/x.mp3", A), "../../Download/x.mp3");
        assert_eq!(entry_path(PLAYLIST_DIR, "Music/A/1.flac", A), "../A/1.flac");
    }

    #[test]
    fn parse_and_write_back_keep_unknown_lines() {
        let text = "\u{feff}#EXTM3U\r\n#PLAYLIST:Yol\r\n#EXTINF:215,Fleetwood Mac - The Chain\r\n#EXTVLCOPT:x\r\n../Fleetwood/The Chain.flac\r\n\r\nunknown/thing.mp3\r\n#END\r\n";
        let m = M3u::parse(text);
        assert_eq!(m.items().len(), 2);
        assert_eq!(m.items()[0].label(), Some("Fleetwood Mac - The Chain"));
        assert_eq!(
            m.items()[0].before,
            vec!["#EXTINF:215,Fleetwood Mac - The Chain", "#EXTVLCOPT:x"]
        );
        assert_eq!(
            m.to_text(),
            "#EXTM3U\n#PLAYLIST:Yol\n#EXTINF:215,Fleetwood Mac - The Chain\n#EXTVLCOPT:x\n../Fleetwood/The Chain.flac\nunknown/thing.mp3\n#END\n"
        );
        assert_eq!(M3u::parse(&m.to_text()), m);
    }
    #[test]
    fn image_line_read_set_replace_remove() {
        let mut m = M3u::parse("#EXTM3U\n#PLAYLIST:x\n#EXTINF:1,a\na.mp3\n");
        assert_eq!(m.image(), None);
        m.set_image(Some("a.jpg".into()));
        assert_eq!(m.image(), Some("a.jpg"));
        assert_eq!(m.to_text(), "#EXTM3U\n#EXTIMG:a.jpg\n#PLAYLIST:x\n#EXTINF:1,a\na.mp3\n");
        m.set_image(Some("b.jpg".into()));
        assert_eq!(m.to_text(), "#EXTM3U\n#EXTIMG:b.jpg\n#PLAYLIST:x\n#EXTINF:1,a\na.mp3\n");
        m.set_image(None);
        assert_eq!(m.image(), None);
        assert_eq!(m.to_text(), "#EXTM3U\n#PLAYLIST:x\n#EXTINF:1,a\na.mp3\n");
        assert_eq!(M3u::parse("#EXTM3U\n#EXTIMG: p.jpg \n").image(), Some("p.jpg"));
        let mut d = M3u::parse("#EXTM3U\n#EXTIMG:1.jpg\n#X\n#EXTIMG:2.jpg\n");
        d.set_image(Some("3.jpg".into()));
        assert_eq!(d.to_text(), "#EXTM3U\n#EXTIMG:3.jpg\n#X\n");
        d.set_image(None);
        assert_eq!(d.to_text(), "#EXTM3U\n#X\n");
    }
    #[test]
    fn new_list_is_a_header_and_push_writes_extinf() {
        let mut m = M3u::new();
        m.push("../A/01.flac".into(), Some((215, "Sia - Snowman".into())));
        m.push("../B/x.mp3".into(), None);
        assert_eq!(
            m.to_text(),
            "#EXTM3U\n#EXTINF:215,Sia - Snowman\n../A/01.flac\n../B/x.mp3\n"
        );
    }
    #[test]
    fn remove_and_move_keep_their_info_lines() {
        let mut m =
            M3u::parse("#EXTM3U\n#EXTINF:1,a\na.mp3\n#EXTINF:2,b\nb.mp3\n#EXTINF:1,a\na.mp3\n");
        m.move_item(2, 0);
        assert_eq!(m.items()[0].path, "a.mp3");
        assert_eq!(m.items()[1].label(), Some("a"));
        let gone = m.remove(1).unwrap();
        assert_eq!(gone.before, vec!["#EXTINF:1,a"]);
        assert_eq!(
            m.to_text(),
            "#EXTM3U\n#EXTINF:1,a\na.mp3\n#EXTINF:2,b\nb.mp3\n"
        );
        assert!(m.remove(9).is_none());
    }
    #[test]
    fn decode_rejects_latin1() {
        assert_eq!(
            decode("\u{feff}#EXTM3U\n".as_bytes()).as_deref(),
            Some("#EXTM3U\n")
        );
        assert_eq!(decode(b"#EXTM3U\nM\xfcrekkep.mp3\n"), None);
    }
    #[test]
    fn resolve_relative_and_dot_dot() {
        assert_eq!(
            resolve(PLAYLIST_DIR, "../Album/01.flac", A).as_deref(),
            Some("Music/Album/01.flac")
        );
        assert_eq!(
            resolve(PLAYLIST_DIR, "./x.mp3", A).as_deref(),
            Some("Music/Playlists/x.mp3")
        );
        assert_eq!(resolve(PLAYLIST_DIR, "../../../x.mp3", A), None);
    }
    #[test]
    fn resolve_windows_absolute_and_file_urls() {
        assert_eq!(
            resolve(PLAYLIST_DIR, "..\\Album\\01.flac", A).as_deref(),
            Some("Music/Album/01.flac")
        );
        assert_eq!(
            resolve(PLAYLIST_DIR, "/storage/emulated/0/Music/A/1.mp3", A).as_deref(),
            Some("Music/A/1.mp3")
        );
        assert_eq!(
            resolve(PLAYLIST_DIR, "/sdcard/Download/1.mp3", A).as_deref(),
            Some("Download/1.mp3")
        );
        assert_eq!(
            resolve(
                PLAYLIST_DIR,
                "file:///storage/emulated/0/Music/My%20Song.mp3",
                A
            )
            .as_deref(),
            Some("Music/My Song.mp3")
        );
        assert_eq!(resolve(PLAYLIST_DIR, "/home/k/Music/1.mp3", A), None);
    }
    #[test]
    fn relative_paths_from_the_list_folder() {
        assert_eq!(
            relative(PLAYLIST_DIR, "Music/Album/01.flac"),
            "../Album/01.flac"
        );
        assert_eq!(
            relative(PLAYLIST_DIR, "Download/x.mp3"),
            "../../Download/x.mp3"
        );
        assert_eq!(relative(PLAYLIST_DIR, "Music/Playlists/x.mp3"), "x.mp3");
    }
    #[test]
    fn labels_stay_on_one_line() {
        let t = Track { title: "A\nB".into(), artist: Some("X\r".into()), ..Default::default() };
        let (secs, label) = extinf(&t);
        assert_eq!(label, "X  - A B");
        let mut m = M3u::new();
        m.push("a.mp3".into(), Some((secs, label)));
        m.push("b.mp3".into(), Some((1, "C\nD".into())));
        assert_eq!(m.to_text(), "#EXTM3U\n#EXTINF:0,X  - A B\na.mp3\n#EXTINF:1,C D\nb.mp3\n");
        assert_eq!(extinf(&Track { title: "A\nB".into(), ..Default::default() }).1, "A B");
    }

    #[test]
    fn strict_percent_and_empty_entries() {
        assert_eq!(resolve(PLAYLIST_DIR, "file:///sdcard/Music/M%C3%BCzik.mp3", A).as_deref(), Some("Music/Müzik.mp3"));
        assert_eq!(resolve(PLAYLIST_DIR, "file:///sdcard/a%zz.mp3", A), None);
        assert_eq!(resolve(PLAYLIST_DIR, "file:///sdcard/a%2.mp3", A), None);
        assert_eq!(resolve(PLAYLIST_DIR, "file:///sdcard/a%+1.mp3", A), None);
        assert_eq!(resolve(PLAYLIST_DIR, "", A), None);
        assert_eq!(resolve(PLAYLIST_DIR, "   ", A), None);
        assert_eq!(resolve(PLAYLIST_DIR, ".", A), None);
        assert_eq!(resolve(PLAYLIST_DIR, "./", A), None);
        assert_eq!(resolve(PLAYLIST_DIR, "../A/../B/x.mp3", A).as_deref(), Some("Music/B/x.mp3"));
    }

    #[test]
    fn extinf_and_names() {
        let t = Track {
            title: "Snowman".into(),
            artist: Some("Sia".into()),
            duration_ms: 165_900,
            ..Default::default()
        };
        assert_eq!(extinf(&t), (165, "Sia - Snowman".into()));
        assert_eq!(
            extinf(&Track {
                title: "x".into(),
                ..Default::default()
            }),
            (0, "x".into())
        );
        assert_eq!(
            file_name("AC/DC: Best?").as_deref(),
            Some("AC_DC_ Best_.m3u8")
        );
        assert_eq!(file_name("  Yol  ").as_deref(), Some("Yol.m3u8"));
        assert_eq!(file_name("   "), None);
        assert_eq!(list_name("Yol.M3U8"), "Yol");
        assert_eq!(list_name("eski.m3u"), "eski");
    }
}
