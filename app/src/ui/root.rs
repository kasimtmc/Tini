//! The app's root: a placeholder showing the app's name until the library's screens come.

use crate::Res;
use kompoz::prelude::*;

#[kompozable]
pub fn Root() {
    Box(modifier = Modifier.fill_max_size(), content_alignment = Alignment::Center, content = || {
        Text(string_resource(Res::string::app_name()));
    });
}
