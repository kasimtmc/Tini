//! Adding the phone's tracks to a playlist: a dialog listing the editable lists and "New playlist", which asks for a
//! name. A track's menu, the album, artist and folder pages and the queue open it.

use crate::Res;
use crate::playlists::{self, Refusal};
use crate::ui::icons;
use crate::ui::tip::Tip;
use crate::ui::shell::{Message, notify};
use crate::ui::glass::{dialog_shape, overlay_glass};
use kompoz::prelude::*;
use std::sync::Arc;
use std::rc::Rc;
use std::sync::OnceLock;

/// What the picker asks about: the tracks to put in a list, and whether it is on the name already.
#[derive(Clone, PartialEq)]
struct Ask {
    ids: Vec<i64>,
    new: bool,
}

fn asking() -> &'static MutableState<Option<Ask>> {
    static STATE: OnceLock<MutableState<Option<Ask>>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(None))
}

/// The local tracks among `ids` (another device's, with ids below zero, aren't on this phone).
fn local(ids: &[i64]) -> Vec<i64> {
    ids.iter().copied().filter(|id| *id > 0).collect()
}

/// Opens the picker for the phone's tracks among `ids`. Nothing when none is.
pub fn open_picker(ids: Vec<i64>) {
    let ids = local(&ids);
    if !ids.is_empty() {
        asking().set(Some(Ask { ids, new: false }));
    }
}

/// Opens the picker straight on "New playlist" (the queue saved as a list).
pub fn open_new(ids: Vec<i64>) {
    let ids = local(&ids);
    if !ids.is_empty() {
        asking().set(Some(Ask { ids, new: true }));
    }
}

/// Whether the picker is open.
pub fn picking() -> bool {
    asking().get().is_some()
}

/// Closes the picker.
pub fn close() {
    asking().set(None);
}

/// An edit's answer: done, it says so; waiting for the system's consent, the dialog goes (the retry says it); refused,
/// it says why and the dialog stays.
fn answered(result: Result<(), Refusal>, id: &str, name: String) {
    match result {
        Ok(()) => {
            close();
            // (the list's name as its file has it, not as it was typed)
            notify(Message::AddedTo(playlists::get(id).map(|p| p.name).unwrap_or(name)));
        }
        Err(Refusal::Pending) => close(),
        Err(e) => playlists::tell(e),
    }
}

/// The picker while one is open. In the shell.
#[kompozable]
pub fn PlaylistPicker() {
    let Some(ask) = asking().get() else { return };
    if ask.new {
        NewListDialog(ask.ids);
    } else {
        ChooseDialog(ask.ids);
    }
}

#[kompozable]
fn ChooseDialog(ids: Vec<i64>) {
    let lists: Vec<(String, String)> =
        playlists::all().iter().filter(|p| p.editable).map(|p| (p.id.clone(), p.name.clone())).collect();
    let new_ids = ids.clone();
    AlertDialog(
        container_color = Color::Transparent, tonal_elevation = 0.dp(), modifier = overlay_glass(Modifier, dialog_shape()), shape = Arc::new(dialog_shape()),
        on_dismiss_request = close,
        confirm_button = || TextButton(on_click = close, content = || Text(string_resource(Res::string::cancel()))),
        title = Some(Rc::new(|| Text(string_resource(Res::string::add_to_playlist()))) as Rc<dyn Fn()>),
        text = Some(Rc::new(move || {
            let (lists, ids, new_ids) = (lists.clone(), ids.clone(), new_ids.clone());
            let scroll = remember_scroll_state();
            Column(modifier = Modifier.vertical_scroll(&scroll), content = move || {
                let new_ids = new_ids.clone();
                Row(
                    modifier = Modifier.fill_max_width()
                        .clickable(on_click = move || asking().set(Some(Ask { ids: new_ids.clone(), new: true })))
                        .padding_hv(8.dp(), 12.dp()),
                    vertical_alignment = Alignment::CenterVertically,
                    horizontal_arrangement = Arrangement::spaced_by(16.dp()),
                    content = || {
                        VectorIcon(icons::plus(), None);
                        Text(string_resource(Res::string::new_playlist()));
                    },
                );
                for (id, name) in lists.clone() {
                    let ids = ids.clone();
                    let (pick, shown) = (id.clone(), name.clone());
                    Row(
                        modifier = Modifier.fill_max_width()
                            .clickable(on_click = move || answered(playlists::add(&pick, &ids), &pick, name.clone()))
                            .padding_hv(8.dp(), 12.dp()),
                        vertical_alignment = Alignment::CenterVertically,
                        horizontal_arrangement = Arrangement::spaced_by(16.dp()),
                        content = move || {
                            VectorIcon(icons::playlist(), None);
                            Text(shown.clone(), max_lines = 1, overflow = TextOverflow::Ellipsis);
                        },
                    );
                }
            });
        }) as Rc<dyn Fn()>),
    );
}

#[kompozable]
fn NewListDialog(ids: Vec<i64>) {
    let field = remember_text_field_state(initial_text = String::new());
    let (typed, tapped) = (field.clone(), field.clone());
    AlertDialog(
        container_color = Color::Transparent, tonal_elevation = 0.dp(), modifier = overlay_glass(Modifier, dialog_shape()), shape = Arc::new(dialog_shape()),
        on_dismiss_request = close,
        confirm_button = move || {
            let (typed, ids) = (typed.clone(), ids.clone());
            TextButton(
                on_click = move || {
                    let name = typed.text();
                    match playlists::create(&name, &ids) {
                        Ok(id) => answered(Ok(()), &id, name.trim().to_string()),
                        Err(e) => answered(Err(e), "", String::new()),
                    }
                },
                content = || Text(string_resource(Res::string::create())),
            );
        },
        dismiss_button = Some(Rc::new(|| TextButton(on_click = close, content = || Text(string_resource(Res::string::cancel())))) as Rc<dyn Fn()>),
        title = Some(Rc::new(|| Text(string_resource(Res::string::new_playlist()))) as Rc<dyn Fn()>),
        text = Some(Rc::new(move || {
            OutlinedTextField(
                tapped.clone(),
                modifier = Modifier.fill_max_width().test_tag("playlist_name"),
                line_limits = TextFieldLineLimits::SingleLine,
            );
        }) as Rc<dyn Fn()>),
    );
}

/// The page bars' "Add all to playlist" button: a tap opens the picker for `ids`.
#[kompozable]
pub fn AddAllButton(ids: Rc<Vec<i64>>) {
    let name = string_resource(Res::string::add_all_to_playlist());
    Tip(name.clone(), move || {
        let (ids, name) = (ids.clone(), name.clone());
        IconButton(
            on_click = move || open_picker(ids.to_vec()),
            content = move || VectorIcon(icons::list_plus(), Some(name.clone())),
        );
    });
}
