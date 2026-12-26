//! The app's root: a placeholder showing the app's name until the library's screens come; it drives the player
//! while there is a queue.

use crate::Res;
use kompoz::prelude::*;

#[kompozable]
pub fn Root() {
    crate::player::PlayerTicker();
    Box(modifier = Modifier.fill_max_size(), content_alignment = Alignment::Center, content = || {
        Text(string_resource(Res::string::app_name()));
    });
}
