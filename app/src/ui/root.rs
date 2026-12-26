//! The app's root: the library read (again on every change), the permission asked for, a placeholder showing the
//! app's name until the library's screens come; it drives the player while there is a queue, and keeps its queue as
//! the app leaves the front.

use crate::Res;
use crate::ui::permission::{LibraryGate, explains};
use kompoz::prelude::*;

#[kompozable]
pub fn Root() {
    crate::library::LibraryLoader();
    crate::player::PlayerTicker();
    LifecycleEventEffect(LifecycleEvent::OnPause, on_event = crate::library::save_queue);
    let status = crate::library::status();
    if explains(status) {
        LibraryGate(status);
        return;
    }
    Box(modifier = Modifier.fill_max_size(), content_alignment = Alignment::Center, content = || {
        Text(string_resource(Res::string::app_name()));
    });
}
