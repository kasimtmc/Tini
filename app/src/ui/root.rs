//! The app's root: the library read (again on every change), the permission asked for, the app's name until the
//! first read, then the library's screens ([`Shell`]); it drives the player while there is a queue (and gets its
//! remote tracks' stream URLs), plays what another device's Tını sends it (asking once whether that device may), steers the one it sent music to, and
//! keeps its queue as the app leaves the front. It beats while its coroutines run: without it, `headless` does that
//! work.

use crate::Res;
use crate::ui::permission::{LibraryGate, explains};
use crate::ui::shell::Shell;
use kompoz::prelude::*;

#[kompozable]
pub fn Root() {
    crate::library::LibraryLoader();
    crate::konrul::KonrulLoader();
    crate::player::PlayerTicker();
    crate::player::StreamResolver();
    crate::remote::receiver::RemoteReceiver();
    crate::headless::UiBeat();
    crate::remote::controller::RemoteController();
    crate::open_remote::RemoteOpener();
    crate::ui::remote_question::RemoteQuestion();
    crate::ui::send::ShownPublisher();
    SystemControls();
    LifecycleEventEffect(LifecycleEvent::OnPause, on_event = crate::library::save_queue);
    let status = crate::library::status();
    if explains(status) {
        crate::ui::shell::OnGround(move || LibraryGate(status));
        return;
    }
    if status.loaded {
        Shell();
        return;
    }
    crate::ui::shell::OnGround(|| {
        Box(modifier = Modifier.fill_max_size(), content_alignment = Alignment::Center, content = || {
            Text(string_resource(Res::string::app_name()));
        });
    });
}

/// The desktop's media keys and the system's player panel; the window's least size.
#[cfg(not(target_os = "android"))]
#[kompozable]
fn SystemControls() {
    crate::media_keys::MediaControls();
    crate::ui::shell::WindowMinimum();
}

/// Android: Tını has no media session (no system control drives its player); local playback starting while the
/// music plays on another device ends that anyway ([`crate::remote::controller::local_started`]).
#[cfg(target_os = "android")]
#[kompozable]
fn SystemControls() {}
