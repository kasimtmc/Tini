//! What shows instead of the library when there is none to show: the permission to ask for (or, refused for good,
//! the app's settings to open), or a word that the phone has no music; on the computer a button to add a folder, or
//! a word that its folders have no songs.

use crate::Res;
use crate::library::Status;
use crate::platform::{Permission, bridge};
use kompoz::prelude::*;

/// Whether the library's screens can't show yet and [`LibraryGate`] explains why.
pub fn explains(s: Status) -> bool {
    s.checked && (s.permission != Permission::Granted || (s.loaded && s.tracks == 0))
}

/// The explanation for `s` (only when [`explains`]): the app's name, a text, and the button that helps.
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
                Permission::Granted => EmptyLibrary(),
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

/// An empty library: the phone has no songs.
#[cfg(target_os = "android")]
#[kompozable]
fn EmptyLibrary() {
    Text(string_resource(Res::string::library_empty()), text_align = TextAlign::Center);
}

/// How often the gate looks whether the scan ended (one that found nothing new tells nothing), ms.
#[cfg(not(target_os = "android"))]
const SCAN_POLL_MS: u64 = 250;

/// An empty library: the computer's, with no folder added (a button to add one), its folders being scanned (a
/// ring), or none of its folders has songs (its folders listed, to add or take out one).
#[cfg(not(target_os = "android"))]
#[kompozable]
fn EmptyLibrary() {
    let folders = crate::settings::get().folders;
    // (a folder just added not read yet, or a scan running: its songs may be coming, the ring shows until both end;
    // looked at again after each read, as a read starts the scan)
    let reading = crate::library::reading();
    let revision = crate::library::status().revision;
    let scanning = remember(|| mutable_state_of(bridge().scanning()));
    let s = scanning.clone();
    LaunchedEffect((reading, revision, folders.len()), async move {
        s.set(bridge().scanning());
        while s.peek() {
            delay_ms(SCAN_POLL_MS).await;
            s.set(bridge().scanning());
        }
    });
    if folders.is_empty() {
        crate::ui::folders::AddSoundsButton();
    } else if reading || scanning.get() {
        IndeterminateCircularProgressIndicator(modifier = Modifier.test_tag("scan_progress"));
    } else {
        Text(string_resource(Res::string::folders_empty()), text_align = TextAlign::Center);
        // (the folders, to fix here: the settings are behind this screen)
        Spacer(modifier = Modifier.height(16.dp()));
        Column(modifier = Modifier.width_in(max = 560.dp()), content = move || {
            crate::ui::folders::MyFolders(folders.clone());
        });
    }
}
