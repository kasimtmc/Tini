//! Tını: plyGround's music player. Its UI (KompozR), shown by the desktop's program (main.rs) and by Android's
//! activity (`android_app!`: the library Android loads).

#![allow(non_snake_case)]

pub mod headless;
pub mod konrul;
pub mod library;
#[cfg(not(target_os = "android"))]
pub mod media_keys;
pub mod open_remote;
pub mod paste;
pub mod picker;
pub mod platform;
pub mod playlists;
pub mod player;
pub mod remote;
pub mod settings;
pub mod tags;
pub mod transfers;
pub mod ui;
pub mod updates;

use kompoz::prelude::*;

kompoz_resources!(public = true);

/// The app's name: its window's title (the text the user reads is the resources' `app_name`).
pub const TITLE: &str = "Tını";

#[kompozable]
pub fn App() {
    // (once, before any player is made: KompozR's own MediaCodec engine on Android, never Media3's ExoPlayer)
    static ENGINE: std::sync::Once = std::sync::Once::new();
    ENGINE.call_once(|| {
        kompoz::media_engine::set_default_android_engine(kompoz::media_engine::AndroidEngine::MediaCodec)
    });
    updates::start();
    let s = settings::get();
    let dark = match s.theme {
        settings::Theme::Auto => is_system_in_dark_theme(),
        settings::Theme::Light => false,
        settings::Theme::Dark => true,
    };
    let scheme = match (s.system_colors, dark) {
        (true, dark) => settings::system_scheme(dark),
        (false, true) => dark_color_scheme(),
        (false, false) => light_color_scheme(),
    };
    // (a language chosen: the app's texts, KompozR's and Material's in it whatever the system's; resources are
    // picked by LocalStrings' locale)
    let mut chosen = Vec::new();
    if let Some(tag) = s.language.tag() {
        chosen.push(kompoz::ui::strings::LocalStrings.provides(kompoz::ui::strings::Strings::for_language(tag)));
        chosen.push(LocalLayoutDirection.provides(LayoutDirection::Ltr));
    }
    KompozitionLocalProvider(&chosen, move || Themed(scheme));
}

/// The app in its colours.
#[kompozable]
fn Themed(scheme: ColorScheme) {
    MaterialTheme(color_scheme = scheme, content = move || {
        // (transparent: the shell lays the ground, and on the desktop the window's frosted glass shows through;
        // a transparent color is no role of the scheme, so its content color is named: else text and icons go black)
        Surface(
            modifier = Modifier.fill_max_size(),
            color = Color::Transparent,
            content_color = MaterialTheme::color_scheme().on_background,
            content = move || ui::root::Root()
        );
    });
}

// (the process's hook: Tını may start with no activity, for Konrul's message: `headless`)
kompoz::android_app!(kompoz::platform::App::new(TITLE), App, process = crate::headless::process_start);
