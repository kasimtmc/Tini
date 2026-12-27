//! The desktop's folders: the system's folder picker (KompozR filekit's: the desktop portal's, else zenity's or
//! kdialog's), opened in the XDG Music folder over the app's window, waited for off the UI thread, what it gives
//! added to the settings; and the settings' "My folders" section: a "+" and the folders, each with an "×" that takes
//! it out of Tını's list (its files stay; a folder that is gone stays listed, said to be missing). The Folders tab of
//! the desktop: the added folders, each browsed down its sub-folders.

use crate::Res;
use crate::settings;
use crate::ui::icons;
use crate::ui::tip::Tip;
use kompoz::prelude::*;
use std::path::{Path, PathBuf};
use tini_library::Folder;
use std::rc::Rc;

/// The folder pickers ([`crate::platform::desktop::pick`]): one open at a time (a second tap waits for the first to
/// close).
#[cfg(not(target_os = "android"))]
static FOLDERS: crate::platform::desktop::pick::Slot =
    crate::platform::desktop::pick::Slot::new(crate::platform::desktop::pick::Kind::Folder);

/// Makes `f` the picker (a test's: the system's dialog isn't shown), called off the UI thread.
#[cfg(not(target_os = "android"))]
#[doc(hidden)]
pub fn set_picker(f: impl Fn() -> Option<String> + Send + Sync + 'static) {
    FOLDERS.set_test(f);
}

/// The folder a picker gave: the portal's `file:///home/u/M%C3%BCzik` as `/home/u/Müzik`; zenity's and kdialog's
/// plain paths as they are.
#[cfg(not(target_os = "android"))]
pub fn picked_folder(picked: &str) -> PathBuf {
    PathBuf::from(kompoz::filekit::PlatformFile::new(picked).path())
}

/// The folder a picker gave (Android's pickers are the system's: no folders picked there).
#[cfg(target_os = "android")]
pub fn picked_folder(picked: &str) -> PathBuf {
    PathBuf::from(picked)
}

/// Opens the folder picker (on no window); the folder chosen is added to the settings.
pub fn pick_folder() {
    pick_folder_over(String::new());
}

/// Opens the folder picker over `parent` (the portal's name of the window, empty: none), in the XDG Music folder; the
/// folder chosen is added to the settings. On the UI thread, the dialog waited for on a thread of its own.
#[cfg(not(target_os = "android"))]
fn pick_folder_over(parent: String) {
    let Some(claim) = FOLDERS.claim() else { return };
    let shown = claim.show(parent, "tini-folder-picker", |picked| {
        if let Ok(Some(picked)) = picked {
            settings::add_folder(picked_folder(&picked));
        }
    });
    if !shown {
        crate::platform::bridge().log("folders: no thread for the folder picker");
    }
}

/// No folders picked on Android (its library is the system's).
#[cfg(target_os = "android")]
fn pick_folder_over(_parent: String) {}

/// A tap's action that opens the picker over this composition's window.
#[kompozable]
fn remember_pick() -> Rc<dyn Fn()> {
    let platform = LocalPlatform.current();
    Rc::new(move || pick_folder_over(platform.get().portal_parent_window().unwrap_or_default()))
}

/// A tap's action that tells the platform this composition's window, before it opens the photo picker (the desktop's
/// portal shows the picker over it).
#[kompozable]
pub fn remember_picker_window() -> Rc<dyn Fn()> {
    let platform = LocalPlatform.current();
    Rc::new(move || {
        let _window = platform.get().portal_parent_window().unwrap_or_default();
        #[cfg(not(target_os = "android"))]
        crate::platform::desktop::files::set_parent_window(_window);
    })
}

/// The button of an empty library with no folders: "Let's add some sounds here", the picker.
#[kompozable]
pub fn AddSoundsButton() {
    let pick = remember_pick();
    Button(on_click = move || pick(), content = || {
        Text(string_resource(Res::string::add_sounds()));
    });
}

/// The settings' "My folders": its heading with a "+", then each folder with an "×".
#[kompozable]
pub fn MyFolders(folders: Vec<PathBuf>) {
    let pick = remember_pick();
    Row(
        modifier = Modifier.fill_max_width().padding_sides(start = 16.dp(), end = 4.dp(), top = 16.dp()),
        vertical_alignment = Alignment::CenterVertically,
        content = move || {
            Text(
                string_resource(Res::string::my_folders()),
                color = MaterialTheme::color_scheme().primary,
                style = MaterialTheme::typography().title_small,
                modifier = Modifier.weight(1.0),
            );
            let (pick, name) = (pick.clone(), string_resource(Res::string::add_folder()));
            Tip(name.clone(), move || {
                let (pick, name) = (pick.clone(), name.clone());
                IconButton(on_click = move || pick(), content = move || VectorIcon(icons::plus(), Some(name.clone())));
            });
        },
    );
    for folder in folders {
        key(&folder.display().to_string(), move || FolderRow(folder.clone()));
    }
}

/// A folder: its path (a missing one says so), the "×" that takes it out of the list.
#[kompozable]
fn FolderRow(folder: PathBuf) {
    let missing = !folder.is_dir();
    Row(
        modifier = Modifier.fill_max_width().padding_sides(start = 16.dp(), end = 4.dp(), top = 4.dp(), bottom = 4.dp()),
        vertical_alignment = Alignment::CenterVertically,
        content = move || {
            let shown = folder.display().to_string();
            Column(modifier = Modifier.weight(1.0).padding_sides(end = 8.dp()), content = move || {
                Text(shown.clone(), style = MaterialTheme::typography().body_large);
                if missing {
                    Text(
                        string_resource(Res::string::folder_missing()),
                        style = MaterialTheme::typography().body_medium,
                        color = MaterialTheme::color_scheme().error,
                    );
                }
            });
            let (folder, name) = (folder.clone(), string_resource(Res::string::remove_folder()));
            Tip(name.clone(), move || {
                let (folder, name) = (folder.clone(), name.clone());
                IconButton(
                    on_click = move || settings::remove_folder(&folder),
                    content = move || VectorIcon(icons::close(), Some(name.clone())),
                );
            });
        },
    );
}

// ---- the desktop's Folders tab: the added folders, browsed down ----

/// Whether the Folders tab starts at the added folders (the desktop's, once one is added: its library is theirs);
/// else every folder with songs, in one list (Android's).
pub fn browses_added() -> bool {
    cfg!(not(target_os = "android")) && !settings::get().folders.is_empty()
}

/// An added folder as the library's paths have it: canonical, absolute, without the leading `/` (as it is when it
/// can't be resolved: gone).
pub fn library_path(folder: &Path) -> String {
    let resolved = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    resolved.to_string_lossy().trim_start_matches('/').trim_end_matches('/').to_string()
}

/// The names the added `folders` show by: each its own last part; two or more alike, each with its parent's name
/// after it ("Müzik (kasim)").
pub fn root_names(folders: &[PathBuf]) -> Vec<String> {
    let own = |f: &PathBuf| f.file_name().map_or_else(|| f.display().to_string(), |n| n.to_string_lossy().into_owned());
    let names: Vec<String> = folders.iter().map(own).collect();
    folders
        .iter()
        .zip(&names)
        .map(|(f, name)| {
            if names.iter().filter(|n| *n == name).count() < 2 {
                return name.clone();
            }
            match f.parent().and_then(|p| p.file_name()) {
                Some(parent) => format!("{name} ({})", parent.to_string_lossy()),
                None => name.clone(),
            }
        })
        .collect()
}

/// Whether the folder at library path `path` is `root` or under it.
fn under(path: &str, root: &str) -> bool {
    root.is_empty() || path == root || path.strip_prefix(root).is_some_and(|rest| rest.starts_with('/'))
}

/// How many tracks the folders of `all` (each with its own tracks) hold at `root` and under it.
pub fn count_under(all: &[Folder], root: &str) -> usize {
    all.iter().filter(|f| under(&f.path, root)).map(|f| f.track_ids.len()).sum()
}

/// What a folder holds: its sub-folders with songs somewhere in them (each its library path and how many), in the
/// folders' order; its own tracks; every track at it and under it (its own first, then its sub-folders', in the
/// folders' order: what its page plays).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Browse {
    pub folders: Vec<(String, usize)>,
    pub tracks: Vec<i64>,
    pub all: Vec<i64>,
}

/// What the folder at library path `path` holds, from `all` (the library's folders, each with its own tracks).
pub fn browse(all: &[Folder], path: &str) -> Browse {
    let mut out = Browse::default();
    let mut below = Vec::new();
    for f in all {
        if f.path == path {
            out.tracks = f.track_ids.clone();
            continue;
        }
        if !under(&f.path, path) {
            continue;
        }
        below.extend_from_slice(&f.track_ids);
        let rest = if path.is_empty() { f.path.as_str() } else { &f.path[path.len() + 1..] };
        let child = rest.split('/').next().unwrap_or(rest);
        let child = if path.is_empty() { child.to_string() } else { format!("{path}/{child}") };
        match out.folders.iter_mut().find(|(p, _)| *p == child) {
            Some((_, n)) => *n += f.track_ids.len(),
            None => out.folders.push((child, f.track_ids.len())),
        }
    }
    out.all = out.tracks.clone();
    out.all.extend(below);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(path: &str, ids: &[i64]) -> Folder {
        Folder { path: path.into(), track_ids: ids.to_vec() }
    }

    #[test]
    fn roots_are_named_by_their_last_part() {
        let folders = [PathBuf::from("/tmp/x/Müzik"), PathBuf::from("/tmp/y/Diğer")];
        assert_eq!(root_names(&folders), vec!["Müzik", "Diğer"]);
    }

    #[test]
    fn alike_roots_say_their_parent() {
        let folders = [PathBuf::from("/home/kasim/Müzik"), PathBuf::from("/mnt/disk/Müzik"), PathBuf::from("/a/Caz")];
        assert_eq!(root_names(&folders), vec!["Müzik (kasim)", "Müzik (disk)", "Caz"]);
    }

    #[test]
    fn a_folder_holds_its_sub_folders_and_tracks() {
        let all = [
            folder("tmp/x/Müzik", &[1]),
            folder("tmp/x/Müzik/Caz", &[2, 3]),
            folder("tmp/x/Müzik/Caz/Eski", &[4]),
            folder("tmp/x/Müzik/Rock", &[5]),
            folder("tmp/x/Müzikler", &[6]),
        ];
        let b = browse(&all, "tmp/x/Müzik");
        assert_eq!(b.tracks, vec![1]);
        assert_eq!(b.folders, vec![("tmp/x/Müzik/Caz".to_string(), 3), ("tmp/x/Müzik/Rock".to_string(), 1)]);
        assert_eq!(count_under(&all, "tmp/x/Müzik"), 5);
        // (played: its own first, then its sub-folders' in the folders' order)
        assert_eq!(b.all, vec![1, 2, 3, 4, 5]);
        // (a folder without songs of its own still leads down)
        let top = browse(&all, "tmp/x");
        assert!(top.tracks.is_empty());
        assert_eq!(top.all, vec![1, 2, 3, 4, 5, 6]);
        assert_eq!(top.folders, vec![("tmp/x/Müzik".to_string(), 5), ("tmp/x/Müzikler".to_string(), 1)]);
        // (the disk's root: every folder under it)
        assert_eq!(browse(&all, "").folders, vec![("tmp".to_string(), 6)]);
    }

    #[test]
    fn a_folder_is_named_as_the_library_has_it() {
        assert_eq!(library_path(Path::new("/nowhere/at/all/")), "nowhere/at/all");
        let dir = std::env::temp_dir();
        let canonical = std::fs::canonicalize(&dir).unwrap();
        assert_eq!(library_path(&dir), canonical.to_str().unwrap().trim_start_matches('/'));
    }
}
