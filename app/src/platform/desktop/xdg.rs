//! The user's XDG folders (Music, Pictures) as `$XDG_CONFIG_HOME/user-dirs.dirs` names them (xdg-user-dirs:
//! `XDG_MUSIC_DIR="$HOME/Müzik"`, `$HOME` expanded, or an absolute path), else `~/Music`, `~/Pictures`. Read anew on
//! each call: the file is a few lines.

use super::{home, xdg_base};
use std::path::{Path, PathBuf};

/// The user's Music folder (whether it exists or not).
pub fn music_dir_root() -> PathBuf {
    user_dir("XDG_MUSIC_DIR", "Music")
}

/// The user's Pictures folder (whether it exists or not).
pub fn pictures_dir_root() -> PathBuf {
    user_dir("XDG_PICTURES_DIR", "Pictures")
}

fn user_dir(key: &str, fallback: &str) -> PathBuf {
    let home = home();
    let file = xdg_base("XDG_CONFIG_HOME", ".config").join("user-dirs.dirs");
    let text = std::fs::read_to_string(file).unwrap_or_default();
    // (a folder set to the home itself is one the user turned off: the default then)
    parse(&text, key, &home).filter(|p| p != &home).unwrap_or_else(|| home.join(fallback))
}

/// `key`'s folder in a `user-dirs.dirs` text (the last line naming it); none if it isn't there or isn't a path the
/// format allows (`"$HOME/…"` or `"/…"`).
fn parse(text: &str, key: &str, home: &Path) -> Option<PathBuf> {
    let mut found = None;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else { continue };
        if name.trim() != key {
            continue;
        }
        let value = value.trim();
        let Some(value) = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) else { continue };
        let value = unescape(value);
        let path = if value == "$HOME" {
            home.to_path_buf()
        } else if let Some(rest) = value.strip_prefix("$HOME/") {
            home.join(rest)
        } else if value.starts_with('/') {
            PathBuf::from(value)
        } else {
            continue;
        };
        found = Some(path);
    }
    found
}

/// A shell-quoted value's backslash escapes (`\"`, `\\`, `\$`) taken off.
fn unescape(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.extend(chars.next()),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_dirs_lines_are_read_as_the_format_allows() {
        let home = Path::new("/home/u");
        let text = "# comment\nXDG_MUSIC_DIR=\"$HOME/Müzik\"\nXDG_PICTURES_DIR=\"/data/My \\\"Pics\\\"\"\n\
                    XDG_VIDEOS_DIR=relative\nXDG_DESKTOP_DIR=\"$HOME\"\n";
        assert_eq!(parse(text, "XDG_MUSIC_DIR", home), Some(PathBuf::from("/home/u/Müzik")));
        assert_eq!(parse(text, "XDG_PICTURES_DIR", home), Some(PathBuf::from("/data/My \"Pics\"")));
        assert_eq!(parse(text, "XDG_VIDEOS_DIR", home), None);
        assert_eq!(parse(text, "XDG_DESKTOP_DIR", home), Some(PathBuf::from("/home/u")));
        assert_eq!(parse(text, "XDG_DOWNLOAD_DIR", home), None);
        assert_eq!(parse("XDG_MUSIC_DIR=\"music\"", "XDG_MUSIC_DIR", home), None);
    }
}
