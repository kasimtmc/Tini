//! What shows instead of the library when there is none to show: the permission to ask for (or, refused for good,
//! the app's settings to open), or a word that the phone has no music.

use crate::Res;
use crate::library::Status;
use crate::platform::{Permission, bridge};
use kompoz::prelude::*;

/// Whether the library's screens can't show yet and [`LibraryGate`] explains why.
pub fn explains(s: Status) -> bool {
    s.checked && (s.permission != Permission::Granted || (s.loaded && s.tracks == 0))
}

/// The explanation for `s` (only when [`explains`]): the app's name, a text, and the button that helps.
/// What an empty library says: the phone's has no songs; the computer's doesn't read any yet (a development host).
pub fn library_empty() -> StringResource {
    if cfg!(target_os = "android") {
        Res::string::library_empty()
    } else {
        Res::string::library_empty_desktop()
    }
}

#[kompozable]
pub fn LibraryGate(s: Status) {
    Column(
        modifier = Modifier.fill_max_size().padding(32.dp()),
        vertical_arrangement = Arrangement::Center,
        horizontal_alignment = Alignment::CenterHorizontally,
        content = move || {
            Text(string_resource(Res::string::app_name()), style = MaterialTheme::typography().headline_medium);
            Spacer(modifier = Modifier.height(16.dp()));
            match s.permission {
                Permission::Granted => {
                    Text(string_resource(library_empty()), text_align = TextAlign::Center);
                }
                Permission::None => {
                    Text(string_resource(Res::string::permission_explain()), text_align = TextAlign::Center);
                    Spacer(modifier = Modifier.height(24.dp()));
                    Button(on_click = || bridge().request_permission(), content = || {
                        Text(string_resource(Res::string::permission_allow()));
                    });
                }
                Permission::Denied => {
                    Text(string_resource(Res::string::permission_explain()), text_align = TextAlign::Center);
                    Spacer(modifier = Modifier.height(24.dp()));
                    Button(on_click = || bridge().open_app_settings(), content = || {
                        Text(string_resource(Res::string::open_settings()));
                    });
                }
            }
        },
    );
}
