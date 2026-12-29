//! The app's settings: the theme and the system's colours, the UI's language, the desktop's folders, and the devices
//! allowed or refused to control this Tını, kept in the app's own files (`settings.txt`, one `name=value` a line, a
//! folder a `folder=<path>` line each, in their order, a device an `allowed=<id>` or `refused=<id>` line; a missing or
//! unknown line keeps its default), a state the UI follows.

use crate::platform::bridge;
use kompoz::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    /// The system's light or dark.
    Auto,
    Light,
    Dark,
}

/// The UI's language: the system's, or Turkish or English whatever the system says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    System,
    Turkish,
    English,
}

impl Language {
    /// The language's tag (none: the system's).
    pub fn tag(self) -> Option<&'static str> {
        match self {
            Language::System => None,
            Language::Turkish => Some("tr"),
            Language::English => Some("en"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub theme: Theme,
    /// The system's colours (made from the wallpaper), else the app's own.
    pub system_colors: bool,
    pub language: Language,
    /// Now Playing's bar: Tını's own (a record and the sound's strings) instead of the plain one.
    pub spectrum_bar: bool,
    /// Updates looked for on their own (20 s after the start, then twice a day).
    pub update_check: bool,
    /// The folders whose music the desktop reads, in the order they were added (Android's are the system's).
    pub folders: Vec<PathBuf>,
    /// The devices (Konrul device ids) let to control this Tını, in the order they were allowed.
    pub allowed: Vec<String>,
    /// The devices refused: not asked again until taken out of the list.
    pub refused: Vec<String>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            theme: Theme::Auto,
            system_colors: true,
            language: Language::System,
            spectrum_bar: false,
            update_check: true,
            folders: Vec::new(),
            allowed: Vec::new(),
            refused: Vec::new(),
        }
    }
}

/// Whether `id` (a device's) can be kept as a line.
pub fn keepable_id(id: &str) -> bool {
    !id.trim().is_empty() && id.trim() == id && !id.contains(['\n', '\r'])
}

impl Settings {
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for line in text.lines() {
            // (a folder's path as written: its spaces and `=` are its own)
            if let Some(path) = line.strip_prefix("folder=") {
                if !path.is_empty() {
                    s.folders.push(PathBuf::from(path));
                }
                continue;
            }
            let Some((name, v)) = line.trim().split_once('=') else { continue };
            match (name.trim(), v.trim()) {
                ("theme", "auto") => s.theme = Theme::Auto,
                ("theme", "light") => s.theme = Theme::Light,
                ("theme", "dark") => s.theme = Theme::Dark,
                ("system_colors", "1") => s.system_colors = true,
                ("system_colors", "0") => s.system_colors = false,
                ("spectrum_bar", "1") => s.spectrum_bar = true,
                ("spectrum_bar", "0") => s.spectrum_bar = false,
                ("update_check", "1") => s.update_check = true,
                ("update_check", "0") => s.update_check = false,
                ("language", "system") => s.language = Language::System,
                ("language", "tr") => s.language = Language::Turkish,
                ("language", "en") => s.language = Language::English,
                ("allowed", id) if keepable_id(id) && !s.allowed.iter().any(|a| a == id) => s.allowed.push(id.to_string()),
                ("refused", id) if keepable_id(id) && !s.refused.iter().any(|r| r == id) => s.refused.push(id.to_string()),
                _ => {}
            }
        }
        s
    }

    pub fn text(&self) -> String {
        let theme = match self.theme {
            Theme::Auto => "auto",
            Theme::Light => "light",
            Theme::Dark => "dark",
        };
        let language = self.language.tag().unwrap_or("system");
        let mut text = format!(
            "theme={theme}\nsystem_colors={}\nlanguage={language}\nspectrum_bar={}\nupdate_check={}\n",
            self.system_colors as u8, self.spectrum_bar as u8, self.update_check as u8
        );
        for folder in &self.folders {
            // (only paths a line can hold: see `add_folder`)
            if let Some(path) = folder.to_str() {
                text.push_str(&format!("folder={path}\n"));
            }
        }
        for id in self.allowed.iter().filter(|id| keepable_id(id)) {
            text.push_str(&format!("allowed={id}\n"));
        }
        for id in self.refused.iter().filter(|id| keepable_id(id)) {
            text.push_str(&format!("refused={id}\n"));
        }
        text
    }
}

static STATE: OnceLock<MutableState<Settings>> = OnceLock::new();

/// Whether the settings were read from the platform's real folder (Android's isn't there before `nativeInit`: what
/// was read before it, from a temporary folder, is read again by [`bridge_ready`]).
static READ_READY: AtomicBool = AtomicBool::new(false);

fn read() -> Settings {
    let b = bridge();
    READ_READY.store(b.is_ready(), Ordering::Relaxed);
    Settings::parse(&std::fs::read_to_string(b.data_dir().join("settings.txt")).unwrap_or_default())
}

fn state() -> &'static MutableState<Settings> {
    STATE.get_or_init(|| mutable_state_of(read()))
}

/// The platform is there now: settings read before it are read again from its folder.
pub fn bridge_ready() {
    if let Some(state) = STATE.get()
        && !READ_READY.load(Ordering::Relaxed)
        && bridge().is_ready()
    {
        state.set(read());
    }
}

/// Reads the settings again from their file.
pub fn reload() {
    state().set(read());
}

/// The settings (a state: the UI follows it).
pub fn get() -> Settings {
    state().get()
}

/// Changes the settings, kept at once.
pub fn change(f: impl FnOnce(&mut Settings)) {
    change_if(|s| {
        f(s);
        true
    });
}

/// One change at a time (the UI's, the folder picker's thread): none read before another one's write.
static WRITING: Mutex<()> = Mutex::new(());

/// Changes the settings if `f` says it changed them (kept at once); whether it did.
fn change_if(f: impl FnOnce(&mut Settings) -> bool) -> bool {
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = state().peek();
    if !f(&mut s) {
        return false;
    }
    let dir = bridge().data_dir();
    let _ = std::fs::create_dir_all(&dir);
    // (written whole or not at all: a crash mid-write never loses the folders; the process's own temporary file)
    let tmp = dir.join(format!("settings.txt.{}.tmp", std::process::id()));
    if std::fs::write(&tmp, s.text()).is_ok() {
        let _ = std::fs::rename(&tmp, dir.join("settings.txt"));
    }
    state().set(s);
    true
}

/// Adds a folder whose music the desktop reads, as it was picked (kept at once, the library told); false if it is
/// there already (by this path or another one to the same folder: a link, a `..`), or its path can't be kept (not
/// UTF-8, or with a line break).
pub fn add_folder(path: PathBuf) -> bool {
    let keepable = path.to_str().is_some_and(|p| !p.is_empty() && !p.contains(['\n', '\r']));
    if !keepable {
        return false;
    }
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let added = change_if(|s| {
        let new = real(&path);
        if s.folders.iter().any(|f| *f == path || real(f) == new) {
            return false;
        }
        s.folders.push(path);
        true
    });
    if added {
        crate::platform::library_changed();
    }
    added
}

/// Takes a folder out of the list (its files stay where they are); kept at once, the library told.
pub fn remove_folder(path: &Path) {
    let removed = change_if(|s| {
        let before = s.folders.len();
        s.folders.retain(|f| f != path);
        s.folders.len() != before
    });
    if removed {
        crate::platform::library_changed();
    }
}

/// The system's colours, dark or light: the desktop's own first (Android 12's, KDE's accent), else the wallpaper's
/// as KompozR reads it, else Material's.
pub fn system_scheme(dark: bool) -> ColorScheme {
    match (is_dynamic_color_available(), is_wallpaper_color_available(), dark) {
        (true, _, true) => dynamic_dark_color_scheme(),
        (true, _, false) => dynamic_light_color_scheme(),
        (false, true, true) => wallpaper_dark_color_scheme(),
        (false, true, false) => wallpaper_light_color_scheme(),
        (false, false, true) => dark_color_scheme(),
        (false, false, false) => light_color_scheme(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_through_their_text() {
        let s = Settings {
            theme: Theme::Dark,
            system_colors: false,
            language: Language::English,
            spectrum_bar: true,
            update_check: false,
            folders: vec![PathBuf::from("/home/u/Müzik"), PathBuf::from("/mnt/x y/a=b ")],
            allowed: vec!["dev-1".into(), "dev-2".into()],
            refused: vec!["dev-3".into()],
        };
        assert_eq!(Settings::parse(&s.text()), s);
    }

    #[test]
    fn missing_or_unknown_lines_keep_the_defaults() {
        assert_eq!(Settings::parse(""), Settings::default());
        let s = Settings::parse("theme=purple\nsystem_colors=maybe\nvolume=11\nno equals sign\n");
        assert_eq!(s, Settings::default());
        assert_eq!(Settings::parse("theme=light").theme, Theme::Light);
    }

    #[test]
    fn spectrum_bar_round_trips() {
        assert!(!Settings::default().spectrum_bar);
        assert!(Settings::parse("spectrum_bar=1\n").spectrum_bar);
        let s = Settings { spectrum_bar: true, ..Settings::default() };
        assert!(Settings::parse(&s.text()).spectrum_bar);
        assert!(!Settings::parse("spectrum_bar=yes\n").spectrum_bar);
    }

    #[test]
    fn update_check_is_on_by_default_and_round_trips() {
        assert!(Settings::default().update_check);
        assert!(!Settings::parse("update_check=0\n").update_check);
        let s = Settings { update_check: false, ..Settings::default() };
        assert!(!Settings::parse(&s.text()).update_check);
        assert!(Settings::parse("update_check=maybe\n").update_check);
    }

    #[test]
    fn devices_are_kept_a_line_each() {
        let s = Settings { allowed: vec!["a1".into()], refused: vec!["r1".into(), "r2".into()], ..Settings::default() };
        assert!(s.text().contains("allowed=a1\nrefused=r1\nrefused=r2\n"));
        // (an empty id and a repeated one are left out)
        let s = Settings::parse("allowed=\nallowed=x\nallowed=x\nrefused=y\n");
        assert_eq!((s.allowed, s.refused), (vec!["x".to_string()], vec!["y".to_string()]));
        assert!(Settings::parse("theme=dark").allowed.is_empty());
    }

    #[test]
    fn the_language_round_trips_and_defaults_to_the_systems() {
        for language in [Language::System, Language::Turkish, Language::English] {
            let s = Settings { language, ..Settings::default() };
            assert_eq!(Settings::parse(&s.text()).language, language);
        }
        assert!(Settings { language: Language::Turkish, ..Settings::default() }.text().contains("language=tr\n"));
        assert_eq!(Settings::parse("language=de").language, Language::System);
        assert_eq!(Settings::parse("theme=dark").language, Language::System);
    }
}
