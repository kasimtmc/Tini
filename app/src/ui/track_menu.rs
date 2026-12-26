//! A track's long-press menu: Play next, Add to queue.

use crate::Res;
use crate::player::player;
use crate::ui::shell::drain_notices;
use kompoz::prelude::*;

/// The menu of track `id`, under the row it is composed in, while `open`.
#[kompozable]
pub fn TrackMenu(id: i64, open: MutableState<bool>) {
    let close = open.clone();
    DropdownMenu(expanded = open.get(), on_dismiss_request = move || close.set(false), content = move || {
        let (a, b) = (open.clone(), open.clone());
        DropdownMenuItem(
            text = || Text(string_resource(Res::string::play_next())),
            leading_icon = Some(std::rc::Rc::new(|| VectorIcon(Icons::AutoMirrored::Outlined::QueueMusic(), None)) as std::rc::Rc<dyn Fn()>),
            on_click = move || {
                a.set(false);
                player().play_next(&[id]);
                drain_notices();
            },
        );
        DropdownMenuItem(
            text = || Text(string_resource(Res::string::add_to_queue())),
            leading_icon = Some(std::rc::Rc::new(|| VectorIcon(Icons::AutoMirrored::Outlined::PlaylistAdd(), None)) as std::rc::Rc<dyn Fn()>),
            on_click = move || {
                b.set(false);
                player().add(&[id]);
                drain_notices();
            },
        );
    });
}
