//! The desktop's folders: the system's folder picker (KompozR filekit's: the desktop portal's, else zenity's or
//! kdialog's), opened in the XDG Music folder over the app's window, waited for off the UI thread, what it gives
//! added to the settings; and the settings' "My folders" section: a "+" and the folders, each with an "×" that takes
//! it out of Tını's list (its files stay; a folder that is gone stays listed, said to be missing).

use crate::Res;
use crate::platform::bridge;
use crate::settings;
use crate::ui::icons;
use kompoz::prelude::*;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

/// A picker: what the dialog gave (a path, or the portal's `file://` address), none if closed without a choice.
type Picker = Arc<dyn Fn() -> Option<String> + Send + Sync>;

/// A test's picker in place of the system's dialog ([`set_picker`]).
static PICKER: RwLock<Option<Picker>> = RwLock::new(None);

/// Whether a picker is open (one at a time: a second tap waits for the first to close).
static OPEN: AtomicBool = AtomicBool::new(false);

/// Makes `f` the picker (a test's: the system's dialog isn't shown), called off the UI thread.
#[doc(hidden)]
pub fn set_picker(f: impl Fn() -> Option<String> + Send + Sync + 'static) {
    *PICKER.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(f));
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

/// Lets the next picker open once this one is done, even if it panicked.
struct Closed;

impl Drop for Closed {
    fn drop(&mut self) {
        OPEN.store(false, Ordering::SeqCst);
    }
}

/// Opens the folder picker (on no window); the folder chosen is added to the settings.
pub fn pick_folder() {
    pick_folder_over(String::new());
}

/// Opens the folder picker over `parent` (the portal's name of the window, empty: none); the folder chosen is added
/// to the settings. On the UI thread (the dialog's title is the app's texts'), the dialog waited for on a thread of
/// its own.
fn pick_folder_over(parent: String) {
    if OPEN.swap(true, Ordering::SeqCst) {
        return;
    }
    let picker = PICKER.read().unwrap_or_else(|e| e.into_inner()).clone();
    let picker = picker.unwrap_or_else(|| system_picker(parent));
    let spawned = std::thread::Builder::new().name("tini-folder-picker".into()).spawn(move || {
        let _closed = Closed;
        if let Some(picked) = picker() {
            settings::add_folder(picked_folder(&picked));
        }
    });
    if spawned.is_err() {
        bridge().log("folders: no thread for the folder picker");
        OPEN.store(false, Ordering::SeqCst);
    }
}

/// The system's folder picker over `parent`, opened in the XDG Music folder (if it is there).
#[cfg(target_os = "linux")]
fn system_picker(parent: String) -> Picker {
    use kompoz::filekit::file_dialog::{FileDialogKind, FileDialogRequest};
    use kompoz::filekit::linux::{ChooserOptions, choose, default_title};
    let music = crate::platform::desktop::xdg::music_dir_root();
    let request = FileDialogRequest {
        kind: FileDialogKind::OpenDirectory,
        directory: if music.is_dir() { music.to_string_lossy().into_owned() } else { String::new() },
        ..FileDialogRequest::default()
    };
    let title = default_title(&request);
    Arc::new(move || {
        let result = choose(&ChooserOptions::from_env(), &parent, &title, &request);
        if result.error.is_some() {
            bridge().log("folders: the folder picker couldn't be shown");
        }
        result.files.into_iter().next()
    })
}

/// No folder picker here (the desktop's is Linux's in this version).
#[cfg(not(target_os = "linux"))]
fn system_picker(_parent: String) -> Picker {
    Arc::new(|| None)
}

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
            let pick = pick.clone();
            IconButton(on_click = move || pick(), content = || {
                VectorIcon(icons::plus(), Some(string_resource(Res::string::add_folder())));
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
            let folder = folder.clone();
            IconButton(on_click = move || settings::remove_folder(&folder), content = || {
                VectorIcon(icons::close(), Some(string_resource(Res::string::remove_folder())));
            });
        },
    );
}
