//! The saved playlists: their tab (a row per list) and a list's page: Play and Shuffle over the tracks its lines
//! resolve to, the lines as rows dragged by a handle to move them and swiped away to remove them (as the queue's),
//! a line whose file is gone dimmed. A list Tını can't change shows no handles and no swiping.

use crate::Res;
use crate::library::{library, local_catalog};
use crate::playlists::{self, Entry, Playlist};
use crate::ui::detail::DetailHeader;
use crate::ui::lists::{Cover, ListHeader, ROW_COVER_PX, RoundIcon, RowBody, known_bad, not_supported_text, tap_track, track_count, unsupported};
use crate::ui::mini_player::artist_or_unknown;
use crate::ui::shell::{BackBar, Screen, WIDE_FROM_DP, page_bottom, push, window_width_dp};
use kompoz::prelude::*;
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
    let (name, id) = (p.name.clone(), p.id.clone());
    Box(
        modifier = Modifier.fill_max_width().test_tag(format!("playlist_{}", p.name)).clickable(on_click = move || {
            push(Screen::Playlist(id.clone()))
        }),
        content = move || {
            RowBody(name.clone(), subtitle.clone(), || RoundIcon(Icons::AutoMirrored::Outlined::QueueMusic()));
        },
    );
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

/// A list's page. One gone (trashed, or its file removed) shows only its bar.
#[kompozable]
pub fn PlaylistPage(id: String) {
    let Some(list) = playlists::get(&id) else {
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
    Column(modifier = Modifier.fill_max_size(), content = move || {
        let send: Option<Rc<dyn Fn()>> = (!ids.is_empty()).then(|| {
            let ids = ids.clone();
            Rc::new(move || crate::ui::send::SendButton(ids.clone())) as Rc<dyn Fn()>
        });
        BackBar(list.name.clone(), actions = send);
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
                            DetailHeader(l.name.clone(), track_count(l.entries.len()), None, i2.clone(), None, wide);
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
    let row = move || {
        let ground = if dragging { colors.surface_container_highest } else { colors.surface };
        let (title, subtitle, cover, ids, bad) = (title.clone(), subtitle.clone(), cover.clone(), ids.clone(), bad.clone());
        let resolved = track.is_some();
        let mut click = Modifier.fill_max_width().test_tag(format!("playlist_row_{index}")).background(ground);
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
                                    VectorIcon(Icons::Outlined::MusicNote(), None, tint = colors.on_surface_variant)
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
                                Icons::Filled::DragHandle(),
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
        row();
        return;
    }
    // (a removed line shifts the copies after it under the keys: a swipe state is kept only while the list is as long)
    key(&format!("swipe{len}"), move || {
    let swipe = remember_swipe_to_dismiss_box_state();
    SwipeToDismissBox(
        state = swipe,
        background_content = move || {
            Box(
                modifier = Modifier.fill_max_size().background(colors.error_container).padding_hv(24.dp(), 0.dp()),
                content_alignment = Alignment::CenterEnd,
                content = move || {
                    VectorIcon(
                        Icons::Outlined::Delete(),
                        Some(string_resource(Res::string::remove_from_playlist())),
                        tint = colors.on_error_container,
                    )
                },
            );
        },
        on_dismiss = move |_| {
            if let Err(e) = playlists::remove(&list, index) {
                playlists::tell(e);
            }
        },
        content = row,
    );
    });
}
