//! The saved playlists: their tab (a row per list) and a list's page: Play and Shuffle over the tracks its lines
//! resolve to, the lines as rows dragged by a handle to move them and swiped away to remove them (as the queue's),
//! a line whose file is gone dimmed. A list Tını can't change shows no handles and no swiping.

use crate::Res;
use crate::library::{library, local_catalog};
use crate::playlists::{self, Cover as PlaylistCoverKind, Entry, Playlist, Refusal};
use crate::ui::detail::DetailHeaderArt;
use crate::ui::icons;
use crate::ui::tip::Tip;
use crate::ui::lists::{BIG_COVER_PX, Cover, ListHeader, ROW_COVER_PX, RowBody, known_bad, not_supported_text, tap_track, track_count, unsupported};
use crate::ui::mini_player::artist_or_unknown;
use crate::ui::queue::{SwipedAway, swiping_tint};
use crate::ui::shell::{BackBar, Screen, WIDE_FROM_DP, page_bottom, pop, push, window_width_dp};
use crate::ui::glass::{dialog_shape, menu_shape, overlay_glass};
use kompoz::prelude::*;
use std::sync::Arc;
use std::rc::Rc;

/// The tab: a row per list, its name and how many lines it holds; a tap opens its page.
#[kompozable]
pub fn PlaylistList(state: LazyListState, bottom: Dp) {
    let lists = playlists::all();
    let title = string_resource(Res::string::tab_playlists());
    LazyColumn(
        modifier = Modifier.fill_max_size(),
        state = Some(state),
        content_padding = PaddingValues::new(0.dp(), 0.dp(), 0.dp(), bottom),
        content = move |this: &mut LazyListScope| {
            let title = title.clone();
            this.item(content = move || ListHeader(title.clone(), String::new(), 24.dp()));
            if lists.is_empty() {
                this.item(content = || {
                    Text(
                        string_resource(Res::string::no_playlists()),
                        color = MaterialTheme::color_scheme().on_surface_variant,
                        modifier = Modifier.padding_hv(24.dp(), 8.dp()),
                    );
                });
            }
            let (keys, rows) = (lists.clone(), lists.clone());
            this.items(
                lists.len() as i32,
                key = Some(Rc::new(move |i: i32| LazyKey::from(format!("p{}", keys[i as usize].id)))),
                item_content = move |i: i32| PlaylistRow(rows[i as usize].clone()),
            );
        },
    );
}

#[kompozable]
fn PlaylistRow(p: Playlist) {
    let subtitle = track_count(p.entries.len());
    let (name, id, cover) = (p.name.clone(), p.id.clone(), p.cover.clone());
    let menu = crate::ui::row_menu::remember_row_menu();
    let ids: Vec<i64> = p.entries.iter().filter_map(|e| e.track).collect();
    let mut list = crate::ui::row_menu::group_items(crate::ui::row_menu::these(ids), None, false);
    // (Konrul's audio files pasted into Music/Tını and added to this list, where it has some to paste: the desktop's)
    if let Some(n) = crate::paste::available() {
        let (id, n) = (p.id.clone(), n as i32);
        list.push(crate::ui::row_menu::Item {
            label: string_resource_formatted(Res::string::paste_from_konrul(), &[&n]),
            icon: icons::download(),
            enabled: true,
            run: Rc::new(move || crate::paste::paste_into_playlist(id.clone())),
        });
    }
    let items = Rc::new(list);
    let modifier = crate::ui::row_menu::right_click(Modifier.fill_max_width(), &menu, items.clone());
    Box(
        modifier = modifier.test_tag(format!("playlist_{}", p.name)).clickable(on_click = move || {
            push(Screen::Playlist(id.clone()))
        }),
        content = move || {
            let cover = cover.clone();
            RowBody(name.clone(), subtitle.clone(), move || {
                PlaylistCover(cover.clone(), ROW_COVER_PX, Modifier.size(48.dp()), 8.dp(), None)
            });
            crate::ui::row_menu::RowMenuView(menu.clone(), items.clone());
        },
    );
}

/// A list's picture: the one it was given, a 2×2 collage of its first four albums' covers (one album's alone when
/// there are fewer than four), or the list icon when no track of it is found. `px`: the size an album's cover is
/// asked in, the cells' too (a cell is shown smaller than the whole, so it is never upscaled, and it shares the
/// album page's cached cover). `name`: what TalkBack reads for it (`None` where the row's text names the list).
#[kompozable]
pub fn PlaylistCover(cover: PlaylistCoverKind, px: u32, modifier: Modifier, corner: Dp, name: Option<String>) {
    let colors = MaterialTheme::color_scheme();
    let modifier = match name {
        Some(name) => modifier.semantics(move |c| c.set_content_description(name.clone())),
        None => modifier,
    };
    match cover {
        PlaylistCoverKind::Picture(path) => Box(
            modifier = modifier.clip(RoundedCornerShape(corner)).background(colors.surface_container_high),
            content = move || {
                AsyncImage(
                    path.to_string_lossy().to_string(),
                    None,
                    modifier = Modifier.fill_max_size().test_tag("playlist_cover_picture"),
                    content_scale = ContentScale::Crop,
                )
            },
        ),
        PlaylistCoverKind::Albums(albums) if albums.len() == 4 => Column(
            modifier = modifier.clip(RoundedCornerShape(corner)),
            content = move || {
                for pair in albums.chunks(2) {
                    let pair = pair.to_vec();
                    Row(modifier = Modifier.weight(1.0).fill_max_width(), content = move || {
                        for (album, uri) in pair.clone() {
                            Cover(album, uri, px, Modifier.weight(1.0).fill_max_height().test_tag("playlist_cover_cell"), 0.dp());
                        }
                    });
                }
            },
        ),
        PlaylistCoverKind::Albums(albums) => match albums.first().cloned() {
            Some((album, uri)) => Cover(album, uri, px, modifier.test_tag("playlist_cover_cell"), corner),
            None => Box(
                modifier = modifier.clip(RoundedCornerShape(corner)).background(colors.secondary_container),
                content_alignment = Alignment::Center,
                content = move || {
                    VectorIcon(icons::playlist(), None::<String>, tint = colors.on_secondary_container)
                },
            ),
        },
    }
}

/// Line `i`'s key: what it is and which copy of it (kept while the lines move around it).
fn line_keys(entries: &[Entry]) -> Vec<String> {
    let mut seen = std::collections::HashMap::<String, usize>::new();
    entries
        .iter()
        .map(|e| {
            let what = match e.track {
                Some(t) => format!("t{t}"),
                None => format!("m{}", e.label),
            };
            let n = seen.entry(what.clone()).or_insert(0);
            *n += 1;
            format!("{what}#{n}")
        })
        .collect()
}

/// The dialog the page's menu asked for.
#[derive(Clone, Copy, PartialEq)]
enum Asking {
    Nothing,
    Rename,
    Delete,
}

/// The page's overflow menu (Rename, Delete) and the dialog it opens.
#[kompozable]
fn PageMenu(list: Rc<Playlist>, open: MutableState<bool>, asking: MutableState<Asking>) {
    let (shut, to_rename, to_delete) = (open.clone(), open.clone(), open.clone());
    let (rename_dialog, delete_dialog) = (asking.clone(), asking.clone());
    let menu_list = list.clone();
    let picker_window = crate::ui::folders::remember_picker_window();
    Box(content = move || {
        let list = menu_list.clone();
        let picker_window = picker_window.clone();
        let (shut, to_rename, to_delete) = (shut.clone(), to_rename.clone(), to_delete.clone());
        let (rename_dialog, delete_dialog) = (rename_dialog.clone(), delete_dialog.clone());
        let opener = open.clone();
        let name = string_resource(Res::string::more_options());
        Tip(name.clone(), move || {
            let (opener, name) = (opener.clone(), name.clone());
            IconButton(
                modifier = Modifier.test_tag("playlist_menu"),
                on_click = move || opener.set(true),
                content = move || VectorIcon(icons::more_vertical(), Some(name.clone())),
            );
        });
        DropdownMenu(
            container_color = Color::Transparent, shadow_elevation = 0.dp(), tonal_elevation = 0.dp(), modifier = overlay_glass(Modifier, menu_shape()), shape = Arc::new(menu_shape()),
            expanded = open.get(), on_dismiss_request = move || shut.set(false), content = move || {
            let (a, b, ra, da) = (to_rename.clone(), to_delete.clone(), rename_dialog.clone(), delete_dialog.clone());
            let (pick_shut, remove_shut, id, id2) = (to_rename.clone(), to_rename.clone(), list.id.clone(), list.id.clone());
            let picker_window = picker_window.clone();
            DropdownMenuItem(
                text = || Text(string_resource(Res::string::choose_cover())),
                on_click = move || {
                    pick_shut.set(false);
                    picker_window();
                    playlists::choose_cover(&id);
                },
            );
            if list.has_picture_line {
                DropdownMenuItem(
                    text = || Text(string_resource(Res::string::remove_cover())),
                    on_click = move || {
                        remove_shut.set(false);
                        if let Err(e) = playlists::remove_cover(&id2) {
                            playlists::tell(e);
                        }
                    },
                );
            }
            DropdownMenuItem(
                text = || Text(string_resource(Res::string::rename())),
                on_click = move || {
                    a.set(false);
                    ra.set(Asking::Rename);
                },
            );
            DropdownMenuItem(
                text = || Text(string_resource(Res::string::delete())),
                on_click = move || {
                    b.set(false);
                    da.set(Asking::Delete);
                },
            );
        });
    });
    match asking.get() {
        Asking::Nothing => {}
        Asking::Rename => RenameDialog(list, asking),
        Asking::Delete => DeleteDialog(list, asking),
    }
}

#[kompozable]
fn RenameDialog(list: Rc<Playlist>, asking: MutableState<Asking>) {
    let field = remember_text_field_state(initial_text = list.name.clone());
    let (typed, tapped, shut, cancel) = (field.clone(), field.clone(), asking.clone(), asking.clone());
    AlertDialog(
        container_color = Color::Transparent, tonal_elevation = 0.dp(), modifier = overlay_glass(Modifier, dialog_shape()), shape = Arc::new(dialog_shape()),
        on_dismiss_request = move || shut.set(Asking::Nothing),
        confirm_button = move || {
            let (typed, asking, list) = (typed.clone(), asking.clone(), list.clone());
            TextButton(
                on_click = move || {
                    let before: Vec<String> = playlists::all().iter().map(|p| p.id.clone()).collect();
                    match playlists::rename(&list.id, &typed.text()) {
                        Ok(()) => {
                            asking.set(Asking::Nothing);
                            // (the file may have a new id: the page goes to the list by it)
                            let moved = playlists::all().iter().find(|p| !before.contains(&p.id)).map(|p| p.id.clone());
                            if let Some(new) = moved {
                                pop();
                                push(Screen::Playlist(new));
                            }
                        }
                        // (waiting for the system's consent: its dialog is up, the retry renames)
                        Err(Refusal::Pending) => asking.set(Asking::Nothing),
                        Err(e) => playlists::tell(e),
                    }
                },
                content = || Text(string_resource(Res::string::rename())),
            );
        },
        dismiss_button = Some(Rc::new(move || {
            let cancel = cancel.clone();
            TextButton(on_click = move || cancel.set(Asking::Nothing), content = || Text(string_resource(Res::string::cancel())))
        }) as Rc<dyn Fn()>),
        text = Some(Rc::new(move || {
            OutlinedTextField(
                tapped.clone(),
                modifier = Modifier.fill_max_width().test_tag("playlist_name"),
                line_limits = TextFieldLineLimits::SingleLine,
            );
        }) as Rc<dyn Fn()>),
    );
}

#[kompozable]
fn DeleteDialog(list: Rc<Playlist>, asking: MutableState<Asking>) {
    let (shut, cancel) = (asking.clone(), asking.clone());
    let question = string_resource(Res::string::delete_playlist_question()).replace("%1$s", &list.name);
    AlertDialog(
        container_color = Color::Transparent, tonal_elevation = 0.dp(), modifier = overlay_glass(Modifier, dialog_shape()), shape = Arc::new(dialog_shape()),
        on_dismiss_request = move || shut.set(Asking::Nothing),
        confirm_button = move || {
            let (asking, list) = (asking.clone(), list.clone());
            TextButton(
                on_click = move || {
                    asking.set(Asking::Nothing);
                    match playlists::delete(&list.id) {
                        Ok(()) => {
                            pop();
                        }
                        // (the system's trash dialog is up: the page goes when the list does)
                        Err(Refusal::Pending) => {}
                        Err(e) => playlists::tell(e),
                    }
                },
                content = || Text(string_resource(Res::string::delete())),
            );
        },
        dismiss_button = Some(Rc::new(move || {
            let cancel = cancel.clone();
            TextButton(on_click = move || cancel.set(Asking::Nothing), content = || Text(string_resource(Res::string::cancel())))
        }) as Rc<dyn Fn()>),
        text = Some(Rc::new(move || Text(question.clone())) as Rc<dyn Fn()>),
    );
}

/// A list's page. One gone (trashed, or its file removed) shows only its bar.
#[kompozable]
pub fn PlaylistPage(id: String) {
    let Some(list) = playlists::get(&id) else {
        // (gone under the page: back to where it came from, from an effect and not in the composition)
        LaunchedEffect(id.clone(), async move {
            pop();
        });
        Column(modifier = Modifier.fill_max_size(), content = || BackBar(String::new()));
        return;
    };
    let wide = window_width_dp() >= WIDE_FROM_DP;
    let ids: Rc<Vec<i64>> = Rc::new(list.entries.iter().filter_map(|e| e.track).collect());
    let keys = Rc::new(line_keys(&list.entries));
    let list = Rc::new(list);
    let state = remember_lazy_list_state();
    let reorder_id = id.clone();
    let reorder = remember_reorderable_lazy_list_state(
        state.clone(),
        // (the header is the list's first item)
        on_move = move |from: LazyListItemInfo, to: LazyListItemInfo| {
            let (from, to) = ((from.index() - 1).max(0) as usize, (to.index() - 1).max(0) as usize);
            if let Err(e) = playlists::move_entry(&reorder_id, from, to) {
                playlists::tell(e);
            }
            async {}
        },
    );
    let bad = known_bad();
    // (the overflow menu's state: whether it is open, and the dialog it asked for)
    let menu = remember(|| mutable_state_of(false));
    let asking = remember(|| mutable_state_of(Asking::Nothing));
    Column(modifier = Modifier.fill_max_size(), content = move || {
        let (send_ids, menu, asking, list) = (ids.clone(), menu.clone(), asking.clone(), list.clone());
        let actions: Rc<dyn Fn()> = Rc::new(move || {
            if !send_ids.is_empty() {
                crate::ui::send::SendButton(send_ids.clone());
            }
            if list.editable {
                PageMenu(list.clone(), menu.clone(), asking.clone());
            }
        });
        BackBar(list.name.clone(), actions = Some(actions));
        let (list, ids, keys, reorder, bad, id) =
            (list.clone(), ids.clone(), keys.clone(), reorder.clone(), bad.clone(), id.clone());
        LazyColumn(
            modifier = Modifier.fill_max_size(),
            state = Some(state.clone()),
            content_padding = PaddingValues::new(0.dp(), 0.dp(), 0.dp(), page_bottom()),
            content = move |this: &mut LazyListScope| {
                let (l, i2) = (list.clone(), ids.clone());
                this.item(key = Some(LazyKey::from("header".to_string())), content = move || {
                    Column(content = {
                        let (l, i2) = (l.clone(), i2.clone());
                        move || {
                            let (cover, name) = (l.cover.clone(), l.name.clone());
                            let art: Rc<dyn Fn()> = Rc::new(move || {
                                let side = if wide { 260.dp() } else { 220.dp() };
                                PlaylistCover(cover.clone(), BIG_COVER_PX, Modifier.size(side), 16.dp(), Some(name.clone()));
                            });
                            DetailHeaderArt(l.name.clone(), track_count(l.entries.len()), Some(art), i2.clone(), None);
                            if !l.editable {
                                Text(
                                    string_resource(Res::string::playlist_read_only()),
                                    color = MaterialTheme::color_scheme().on_surface_variant,
                                    modifier = Modifier.padding_sides(start = 24.dp(), end = 24.dp(), bottom = 12.dp()),
                                );
                            }
                        }
                    });
                });
                let (k, rows, ids, keys, reorder, bad, id) =
                    (keys.clone(), list.clone(), ids.clone(), keys.clone(), reorder.clone(), bad.clone(), id.clone());
                this.items(
                    list.entries.len() as i32,
                    key = Some(Rc::new(move |i: i32| LazyKey::from(k[i as usize].clone()))),
                    item_content = move |i: i32| {
                        let i = i as usize;
                        let (entry, editable, len) = (rows.entries[i].clone(), rows.editable, rows.entries.len());
                        // (where among the playable lines this one is: what a tap plays from)
                        let at = rows.entries[..i].iter().filter(|e| e.track.is_some()).count();
                        let (ids, bad, id, key, reorder) = (ids.clone(), bad.clone(), id.clone(), keys[i].clone(), reorder.clone());
                        if editable {
                            ReorderableItem(reorder, LazyKey::from(key), content = move |dragging: bool| {
                                LineRow(id.clone(), i, entry.clone(), at, ids.clone(), bad.clone(), true, dragging, len);
                            });
                        } else {
                            LineRow(id, i, entry, at, ids, bad, false, false, len);
                        }
                    },
                );
            },
        );
    });
}

/// A line: the track it resolves to (its cover, title and artist), or its label dimmed with "Not found". Swiped
/// away it leaves the file; the handle moves it.
#[kompozable]
fn LineRow(list: String, index: usize, entry: Entry, at: usize, ids: Rc<Vec<i64>>, bad: Rc<std::collections::HashSet<i64>>, editable: bool, dragging: bool, len: usize) {
    let colors = MaterialTheme::color_scheme();
    let track = entry.track.and_then(|t| library().get(t).cloned());
    let (title, subtitle, why) = match &track {
        Some(t) => {
            let why = unsupported(t, &bad);
            let sub = match why {
                Some(label) => not_supported_text(label),
                None => artist_or_unknown(&t.artist),
            };
            (t.title.clone(), sub, why.is_some())
        }
        None => (entry.label.clone(), string_resource(Res::string::playlist_missing()), false),
    };
    let dim = track.is_none() || why;
    let cover = track.as_ref().map(|t| (t.album_id, t.uri.clone()));
    // (at rest the row has no background of its own, the page's shows; a row being swiped is tinted, see-through,
    // the swipe's red only beside it; a dragged row keeps its lift)
    let row = move |swiping: bool| {
        let ground = if dragging {
            Some(colors.surface_container_highest)
        } else if swiping {
            Some(swiping_tint(&colors))
        } else {
            None
        };
        let (title, subtitle, cover, ids, bad) = (title.clone(), subtitle.clone(), cover.clone(), ids.clone(), bad.clone());
        let resolved = track.is_some();
        let mut click = Modifier.fill_max_width().test_tag(format!("playlist_row_{index}"));
        if let Some(ground) = ground {
            click = click.background(ground);
        }
        click = click.clickable(on_click = move || {
            if resolved {
                tap_track(&local_catalog(), &ids, at, &bad);
            }
        });
        Row(
            modifier = click.padding_sides(start = 16.dp(), top = 8.dp(), bottom = 8.dp(), end = if editable { 4.dp() } else { 16.dp() }),
            vertical_alignment = Alignment::CenterVertically,
            horizontal_arrangement = Arrangement::spaced_by(16.dp()),
            content = move || {
                let faded = if dim { 0.38 } else { 1.0 };
                let (title, subtitle, cover) = (title.clone(), subtitle.clone(), cover.clone());
                Row(
                    modifier = Modifier.weight(1.0).alpha(faded),
                    vertical_alignment = Alignment::CenterVertically,
                    horizontal_arrangement = Arrangement::spaced_by(16.dp()),
                    content = move || {
                        if let Some((album, uri)) = cover.clone() {
                            Cover(album, uri, ROW_COVER_PX, Modifier.size(48.dp()), 8.dp());
                        } else {
                            Box(
                                modifier = Modifier.size(48.dp()).clip(RoundedCornerShape(8.dp())).background(colors.surface_container_high),
                                content_alignment = Alignment::Center,
                                content = move || {
                                    VectorIcon(icons::music_note(), None, tint = colors.on_surface_variant)
                                },
                            );
                        }
                        let (title, subtitle) = (title.clone(), subtitle.clone());
                        Column(modifier = Modifier.weight(1.0), content = move || {
                            Text(title.clone(), max_lines = 1, overflow = TextOverflow::Ellipsis);
                            Text(
                                subtitle.clone(),
                                style = MaterialTheme::typography().body_medium,
                                color = colors.on_surface_variant,
                                max_lines = 1,
                                overflow = TextOverflow::Ellipsis,
                            );
                        });
                    },
                );
                if editable {
                    Box(
                        modifier = Modifier.size(48.dp()).test_tag("drag_handle").draggable_handle(),
                        content_alignment = Alignment::Center,
                        content = move || {
                            VectorIcon(
                                icons::drag_vertical(),
                                Some(string_resource(Res::string::drag_to_reorder())),
                                tint = colors.on_surface_variant,
                            )
                        },
                    );
                }
            },
        );
    };
    if !editable {
        row(false);
        return;
    }
    // (a removed line shifts the copies after it under the keys: a swipe state is kept only while the list is as long)
    key(&format!("swipe{len}"), move || {
    let swipe = remember_swipe_to_dismiss_box_state();
    let (behind, over) = (swipe.clone(), swipe.clone());
    SwipeToDismissBox(
        state = swipe,
        background_content = move || SwipedAway(behind.clone(), string_resource(Res::string::remove_from_playlist())),
        on_dismiss = move |_| {
            if let Err(e) = playlists::remove(&list, index) {
                playlists::tell(e);
            }
        },
        content = move || row(over.dismiss_direction() != SwipeToDismissBoxValue::Settled),
    );
    });
}
