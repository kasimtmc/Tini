//! A track's long-press menu: Play next, Add to queue. Another device's track is made known to the player first.

use crate::Res;
use crate::player::player;
use crate::remote::remote_tracks;
use crate::ui::shell::drain_notices;
use kompoz::prelude::*;

/// Makes track `id` of `device` (another device's, if any) known to the player.
fn know(device: &Option<String>, id: i64) {
    if let Some(d) = device {
        player().know(remote_tracks(d, &[id]));
    }
}

/// The menu of track `id` (of `device`, another device's), under the row it is composed in, while `open`.
#[kompozable]
pub fn TrackMenu(id: i64, device: Option<String>, open: MutableState<bool>) {
    let close = open.clone();
    DropdownMenu(expanded = open.get(), on_dismiss_request = move || close.set(false), content = move || {
        let (a, b) = (open.clone(), open.clone());
        let (d1, d2) = (device.clone(), device.clone());
        DropdownMenuItem(
            text = || Text(string_resource(Res::string::play_next())),
            leading_icon = Some(std::rc::Rc::new(|| VectorIcon(Icons::AutoMirrored::Outlined::QueueMusic(), None)) as std::rc::Rc<dyn Fn()>),
            on_click = move || {
                a.set(false);
                know(&d1, id);
                player().play_next(&[id]);
                drain_notices();
            },
        );
        DropdownMenuItem(
            text = || Text(string_resource(Res::string::add_to_queue())),
            leading_icon = Some(std::rc::Rc::new(|| VectorIcon(Icons::AutoMirrored::Outlined::PlaylistAdd(), None)) as std::rc::Rc<dyn Fn()>),
            on_click = move || {
                b.set(false);
                know(&d2, id);
                player().add(&[id]);
                drain_notices();
            },
        );
    });
}
