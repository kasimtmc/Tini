//! A track's long-press menu: Play next, Add to queue. Another device's track is made known to the player first,
//! and may be downloaded to this phone; a local one may be added to a playlist, sent, and have its info edited.

use crate::Res;
use crate::player::player;
use crate::remote::remote_tracks;
use crate::ui::shell::drain_notices;
use crate::ui::glass::{menu_shape, overlay_glass};
use kompoz::prelude::*;
use std::sync::Arc;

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
    DropdownMenu(
            container_color = Color::Transparent, shadow_elevation = 0.dp(), tonal_elevation = 0.dp(), modifier = overlay_glass(Modifier, menu_shape()), shape = Arc::new(menu_shape()),
            expanded = open.get(), on_dismiss_request = move || close.set(false), content = move || {
        let (a, b) = (open.clone(), open.clone());
        let (d1, d2, d3) = (device.clone(), device.clone(), device.clone());
        let c = open.clone();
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
        // (only a local track: another device's isn't on this phone)
        if d3.is_none() {
            let f = open.clone();
            DropdownMenuItem(
                text = || Text(string_resource(Res::string::add_to_playlist_menu())),
                leading_icon = Some(std::rc::Rc::new(|| VectorIcon(Icons::AutoMirrored::Outlined::PlaylistAdd(), None)) as std::rc::Rc<dyn Fn()>),
                on_click = move || {
                    f.set(false);
                    crate::ui::add_to_playlist::open_picker(vec![id]);
                },
            );
        }
        // (only a local track: another device's isn't on this phone, and there must be a device to send to)
        if d3.is_none() && crate::ui::send::can_send() {
            let e = open.clone();
            DropdownMenuItem(
                text = || Text(string_resource(Res::string::send_to())),
                leading_icon = Some(std::rc::Rc::new(|| VectorIcon(Icons::AutoMirrored::Outlined::Send(), None)) as std::rc::Rc<dyn Fn()>),
                // (one transfer at a time)
                enabled = crate::transfers::running().is_none(),
                on_click = move || {
                    e.set(false);
                    crate::ui::send::send(vec![id]);
                },
            );
        }
        // (only a local track whose tags Tını writes: another device's isn't on this phone)
        if d3.is_none() && crate::library::library().get(id).is_some_and(crate::tags::may_edit) {
            let g = open.clone();
            DropdownMenuItem(
                text = || Text(string_resource(Res::string::edit_info())),
                leading_icon = Some(std::rc::Rc::new(|| VectorIcon(Icons::Outlined::Edit(), None)) as std::rc::Rc<dyn Fn()>),
                on_click = move || {
                    g.set(false);
                    crate::ui::tag_editor::open_editor(vec![id]);
                },
            );
        }
        // (only another device's track: a local one is on this phone already)
        if let Some(d) = d3 {
            DropdownMenuItem(
                text = || Text(string_resource(Res::string::download_here())),
                leading_icon = Some(std::rc::Rc::new(|| VectorIcon(Icons::Outlined::Download(), None)) as std::rc::Rc<dyn Fn()>),
                // (one transfer at a time)
                enabled = crate::transfers::running().is_none(),
                on_click = move || {
                    c.set(false);
                    let paths: Vec<String> = remote_tracks(&d, &[id]).into_iter().map(|t| t.path).collect();
                    if !paths.is_empty() {
                        crate::transfers::download(&d, paths);
                    }
                },
            );
        }
    });
}
