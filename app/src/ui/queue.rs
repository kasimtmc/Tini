//! The queue: its tracks in play order, the current one marked. A row is dragged by its handle to move it, swiped
//! away to remove it, tapped to play it.

use crate::Res;
use crate::player::player;
use crate::ui::icons;
use crate::ui::tip::Tip;
use crate::ui::lists::{Cover, ROW_COVER_PX};
use crate::ui::mini_player::artist_or_unknown;
use crate::ui::shell::{BackBar, drain_notices};
use kompoz::prelude::*;
use std::rc::Rc;

/// Row `i`'s key: its queue entry's (kept while the queue changes around it; two copies of a track are two).
fn row_key(keys: &[u64], i: usize) -> LazyKey {
    // (the keys follow the queue; the index only if they ever didn't)
    LazyKey::from(keys.get(i).map_or(-(i as i64) - 1, |k| *k as i64))
}

#[kompozable]
pub fn QueueScreen() {
    let p = player();
    let ids = Rc::new(p.queue_ids());
    let current = p.current_index();
    let keys = Rc::new(p.queue_keys());
    let list = remember_lazy_list_state();
    let reorder = remember_reorderable_lazy_list_state(
        list.clone(),
        on_move = move |from: LazyListItemInfo, to: LazyListItemInfo| {
            player().move_item(from.index() as usize, to.index() as usize);
            async {}
        },
    );
    // (the queue's local tracks, saved as a new list: another device's aren't on this phone)
    let local = ids.clone();
    let save_button: Rc<dyn Fn()> = Rc::new(move || {
        let (local, name) = (local.clone(), string_resource(Res::string::save_queue_as_playlist()));
        Tip(name.clone(), move || {
            let (local, name) = (local.clone(), name.clone());
            let enabled = !local.is_empty();
            IconButton(
                on_click = move || crate::ui::add_to_playlist::open_new(local.to_vec()),
                enabled = enabled,
                content = move || VectorIcon(icons::list_plus(), Some(name.clone())),
            );
        });
    });
    Column(modifier = Modifier.fill_max_size(), content = move || {
        let save = save_button.clone();
        BackBar(string_resource(Res::string::queue()), actions = Some(save));
        let (ids, keys, reorder) = (ids.clone(), keys.clone(), reorder.clone());
        LazyColumn(
            modifier = Modifier.fill_max_size(),
            state = Some(list.clone()),
            content_padding = PaddingValues::new(0.dp(), 0.dp(), 0.dp(), 16.dp()),
            content = move |this: &mut LazyListScope| {
                let (k, rows, keys, reorder) = (keys.clone(), ids.clone(), keys.clone(), reorder.clone());
                this.items(
                    ids.len() as i32,
                    key = Some(Rc::new(move |i: i32| row_key(&k, i as usize))),
                    item_content = move |i: i32| {
                        let i = i as usize;
                        let id = rows[i];
                        let reorder = reorder.clone();
                        ReorderableItem(reorder, row_key(&keys, i), content = move |dragging: bool| {
                            QueueRow(i, id, current == Some(i), dragging);
                        });
                    },
                );
            },
        );
    });
}

/// What a row being swiped is tinted with: see-through, the page's ground showing (what it uncovers is red only
/// beside it, [`SwipedAway`]).
pub fn swiping_tint(colors: &ColorScheme) -> Color {
    named_args!(colors.on_surface.copy(alpha = 0.08))
}

/// Behind a row being swiped away: red in the strip the row uncovered (nothing under the row, whose tint is
/// see-through), the delete icon (`description`) once the strip has room for it.
#[kompozable]
pub fn SwipedAway(state: SwipeToDismissBoxState, description: String) {
    let direction = state.dismiss_direction();
    // (nothing behind a settled row: it is transparent)
    if direction == SwipeToDismissBoxValue::Settled {
        return;
    }
    let colors = MaterialTheme::color_scheme();
    let uncovered = (state.require_offset().abs() / LocalDensity.current().density).dp();
    let from_start = direction == SwipeToDismissBoxValue::StartToEnd;
    let side = if from_start { Alignment::CenterStart } else { Alignment::CenterEnd };
    Box(modifier = Modifier.fill_max_size(), content_alignment = side.clone(), content = move || {
        let description = description.clone();
        Box(
            modifier = Modifier.width(uncovered).fill_max_height().background(colors.error_container),
            content_alignment = side.clone(),
            content = move || {
                // (24 dp in from the edge, 24 dp wide, 24 dp to spare)
                if uncovered >= 72.dp() {
                    VectorIcon(
                        icons::trash(),
                        Some(description.clone()),
                        tint = colors.on_error_container,
                        modifier = Modifier.padding_hv(24.dp(), 0.dp()),
                    )
                }
            },
        );
    });
}

/// A row of the queue: swiped either way, it leaves the queue.
#[kompozable]
fn QueueRow(index: usize, id: i64, current: bool, dragging: bool) {
    // (the library's track, or another device's the queue holds)
    let Some(t) = player().track(id) else { return };
    let colors = MaterialTheme::color_scheme();
    let swipe = remember_swipe_to_dismiss_box_state();
    let (behind, over) = (swipe.clone(), swipe.clone());
    let tag = if current { "current".to_string() } else { format!("queue_{id}") };
    let menu = crate::ui::row_menu::remember_row_menu();
    let items = Rc::new(crate::ui::row_menu::queue_items(index));
    SwipeToDismissBox(
        state = swipe,
        background_content = move || SwipedAway(behind.clone(), string_resource(Res::string::remove_from_queue())),
        on_dismiss = move |_| {
            player().remove(index);
            drain_notices();
        },
        content = move || {
            // (a row at rest has no background of its own: the page's shows; red must not show through a swiped one)
            let swiping = over.dismiss_direction() != SwipeToDismissBoxValue::Settled;
            let ground = if dragging {
                Some(colors.surface_container_highest)
            } else if current {
                Some(colors.secondary_container)
            } else if swiping {
                Some(swiping_tint(&colors))
            } else {
                None
            };
            let t = t.clone();
            let mut base = Modifier.fill_max_width().test_tag(tag.clone());
            if let Some(ground) = ground {
                base = base.background(ground);
            }
            let base = crate::ui::row_menu::right_click(base, &menu, items.clone());
            let (menu, items) = (menu.clone(), items.clone());
            Box(content = move || {
            let t = t.clone();
            Row(
                modifier = base
                    .clickable(on_click = move || {
                        crate::remote::controller::jump(index);
                        drain_notices();
                    })
                    .padding_sides(start = 16.dp(), top = 8.dp(), bottom = 8.dp(), end = 4.dp()),
                vertical_alignment = Alignment::CenterVertically,
                horizontal_arrangement = Arrangement::spaced_by(16.dp()),
                content = move || {
                    Cover(t.album_id, t.uri.clone(), ROW_COVER_PX, Modifier.size(48.dp()), 8.dp());
                    let (title, artist) = (t.title.clone(), artist_or_unknown(&t.artist));
                    Column(modifier = Modifier.weight(1.0), content = move || {
                        let tint = if current { colors.primary } else { colors.on_surface };
                        Text(title.clone(), color = tint, max_lines = 1, overflow = TextOverflow::Ellipsis);
                        Text(
                            artist.clone(),
                            style = MaterialTheme::typography().body_medium,
                            color = colors.on_surface_variant,
                            max_lines = 1,
                            overflow = TextOverflow::Ellipsis,
                        );
                    });
                    if current {
                        VectorIcon(icons::waveform(), None, tint = colors.primary);
                    }
                    Box(
                        modifier = Modifier.size(48.dp()).draggable_handle(),
                        content_alignment = Alignment::Center,
                        content = move || {
                            VectorIcon(
                                icons::drag_vertical(),
                                Some(string_resource(Res::string::drag_to_reorder())),
                                tint = colors.on_surface_variant,
                            )
                        },
                    );
                },
            );
            crate::ui::row_menu::RowMenuView(menu.clone(), items.clone());
            });
        },
    );
}
