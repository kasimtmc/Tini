//! The app's settings: the theme and the system's colours, kept in the app's own files (`settings.txt`, one
//! `name=value` a line; a missing or unknown line keeps its default), a state the UI follows.

use crate::platform::bridge;
use kompoz::prelude::*;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    /// The system's light or dark.
    Auto,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub theme: Theme,
    /// The system's colours (made from the wallpaper), else the app's own.
    pub system_colors: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { theme: Theme::Auto, system_colors: true }
    }
}

impl Settings {
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for line in text.lines() {
            let Some((name, v)) = line.trim().split_once('=') else { continue };
            match (name.trim(), v.trim()) {
                ("theme", "auto") => s.theme = Theme::Auto,
                ("theme", "light") => s.theme = Theme::Light,
                ("theme", "dark") => s.theme = Theme::Dark,
                ("system_colors", "1") => s.system_colors = true,
                ("system_colors", "0") => s.system_colors = false,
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
        format!("theme={theme}\nsystem_colors={}\n", self.system_colors as u8)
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
    let mut s = get();
    f(&mut s);
    let dir = bridge().data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("settings.txt"), s.text());
    state().set(s);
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
        let s = Settings { theme: Theme::Dark, system_colors: false };
        assert_eq!(Settings::parse(&s.text()), s);
    }

    #[test]
    fn missing_or_unknown_lines_keep_the_defaults() {
        assert_eq!(Settings::parse(""), Settings::default());
        let s = Settings::parse("theme=purple\nsystem_colors=maybe\nvolume=11\nno equals sign\n");
        assert_eq!(s, Settings::default());
        assert_eq!(Settings::parse("theme=light").theme, Theme::Light);
    }
}
