//! The app's root: the library read (again on every change), the permission asked for, the app's name until the
//! first read, then the library's screens ([`Shell`]); it drives the player while there is a queue (and gets its
//! remote tracks' stream URLs), and keeps its queue as the app leaves the front.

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
    crate::ui::send::ShownPublisher();
    LifecycleEventEffect(LifecycleEvent::OnPause, on_event = crate::library::save_queue);
    let status = crate::library::status();
    if explains(status) {
        LibraryGate(status);
        return;
    }
    if status.loaded {
        Shell();
        return;
    }
    Box(modifier = Modifier.fill_max_size(), content_alignment = Alignment::Center, content = || {
        Text(string_resource(Res::string::app_name()));
    });
}
