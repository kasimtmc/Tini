//! A row's menu, as Raf's: a right click (the Menu key, Shift+F10) opens it where it was asked for, a track's long
//! press under its row. On Linux the platform has no context menu of its own, so it is Tını's glass one; where it has
//! one (Windows, macOS) it is that, with the same items. Each content its own items: a track's ([`track_items`]), a
//! group of tracks' (an artist, an album, a folder, a playlist: [`group_items`]), a queued track's ([`queue_items`]).
//! Android keeps its long presses: no right click there.

use crate::Res;
use crate::player::player;
use crate::remote::remote_tracks;
use crate::ui::glass::{menu_shape, overlay_glass};
use crate::ui::icons;
use crate::ui::shell::drain_notices;
use kompoz::prelude::*;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

/// One thing a menu does.
#[derive(Clone)]
pub struct Item {
    pub label: String,
    pub icon: ImageVector,
    pub enabled: bool,
    pub run: Rc<dyn Fn()>,
}

fn item(label: String, icon: ImageVector, run: impl Fn() + 'static) -> Item {
    Item { label, icon, enabled: true, run: Rc::new(run) }
}

/// A row's menu: whether it is open, and where it was asked for (the row's coordinates; none: under the row).
#[derive(Clone)]
pub struct RowMenu {
    pub open: MutableState<bool>,
    at: Rc<Cell<Option<Offset>>>,
}

impl RowMenu {
    /// Opens it under the row (a long press).
    pub fn open_under(&self) {
        self.at.set(None);
        self.open.set(true);
    }
}

#[kompozable]
pub fn remember_row_menu() -> RowMenu {
    RowMenu { open: remember(|| mutable_state_of(false)), at: remember(|| Rc::new(Cell::new(None))) }
}

/// `modifier` with the right click opening `menu` of `items` (nothing on Android, nor without items).
#[kompozable]
pub fn right_click(modifier: Modifier, menu: &RowMenu, items: Rc<Vec<Item>>) -> Modifier {
    if cfg!(target_os = "android") || items.is_empty() {
        return modifier;
    }
    let look = menu_look();
    let fallback: Rc<dyn Fn(Offset)> = {
        let menu = menu.clone();
        Rc::new(move |at: Offset| {
            // (what Konrul has to paste asked again: a folder's menu shows it as it comes)
            crate::paste::refresh();
            menu.at.set(Some(at));
            menu.open.set(true);
        })
    };
    modifier.platform_context_menu(fallback = Some(fallback), items = move |scope: &MenuScope| {
        for i in items.iter() {
            let icon = Rc::new(MenuIcon { vector: VectorPainter::new(i.icon.clone(), look.density), tint: look.tint }) as Rc<dyn Painter>;
            let run = i.run.clone();
            named_args!(scope.Item(i.label.clone(), icon = Some(icon), enabled = i.enabled, move || run()));
        }
    })
}

/// `menu` of `items`, composed in the row's box: where it was asked for, else under the row.
#[kompozable]
pub fn RowMenuView(menu: RowMenu, items: Rc<Vec<Item>>) {
    if !menu.open.get() || items.is_empty() {
        return;
    }
    let density = LocalDensity.current();
    let at = menu.at.get().unwrap_or(Offset::new(0.0, 0.0));
    let (x, y) = (density.to_dp(at.x), density.to_dp(at.y));
    Box(modifier = Modifier.offset(x, y), content = move || {
        let (open, close, items) = (menu.open.clone(), menu.open.clone(), items.clone());
        DropdownMenu(
            container_color = Color::Transparent, shadow_elevation = 0.dp(), tonal_elevation = 0.dp(), modifier = overlay_glass(Modifier, menu_shape()), shape = Arc::new(menu_shape()),
            expanded = open.get(), on_dismiss_request = move || close.set(false), content = move || {
            for i in items.iter() {
                let (icon, run, shut, label) = (i.icon.clone(), i.run.clone(), open.clone(), i.label.clone());
                DropdownMenuItem(
                    text = move || Text(label.clone()),
                    leading_icon = Some(Rc::new(move || VectorIcon(icon.clone(), None)) as Rc<dyn Fn()>),
                    enabled = i.enabled,
                    on_click = move || {
                        shut.set(false);
                        run();
                    },
                );
            }
        });
    });
}

/// Makes `ids` of `device` (another device's, if any) known to the player.
fn know(device: &Option<String>, ids: &[i64]) {
    if let Some(d) = device {
        player().know(remote_tracks(d, ids));
    }
}

/// A track's: Play next, Add to queue; a local one's also Add to playlist, Send to, Edit info; another device's
/// Download here.
#[kompozable]
pub fn track_items(id: i64, device: Option<String>) -> Vec<Item> {
    let (d1, d2) = (device.clone(), device.clone());
    let mut items = vec![
        item(string_resource(Res::string::play_next()), icons::list_ordered(), move || {
            know(&d1, &[id]);
            player().play_next(&[id]);
            drain_notices();
        }),
        item(string_resource(Res::string::add_to_queue()), icons::list_plus(), move || {
            know(&d2, &[id]);
            player().add(&[id]);
            drain_notices();
        }),
    ];
    match device {
        // (only a local track: another device's isn't on this device)
        None => {
            items.push(item(string_resource(Res::string::add_to_playlist_menu()), icons::list_plus(), move || {
                crate::ui::add_to_playlist::open_picker(vec![id]);
            }));
            // (there must be a device to send to; one transfer at a time)
            if crate::ui::send::can_send() {
                let mut send = item(string_resource(Res::string::send_to()), icons::paper_plane(), move || crate::ui::send::send(vec![id]));
                send.enabled = crate::transfers::running().is_none();
                items.push(send);
            }
            // (only a track whose tags Tını writes)
            if crate::library::library().get(id).is_some_and(crate::tags::may_edit) {
                items.push(item(string_resource(Res::string::edit_info()), icons::pencil(), move || {
                    crate::ui::tag_editor::open_editor(vec![id]);
                }));
            }
        }
        // (only another device's track: a local one is here already; one transfer at a time)
        Some(d) => {
            let mut download = item(string_resource(Res::string::download_here()), icons::download(), move || {
                let paths: Vec<String> = remote_tracks(&d, &[id]).into_iter().map(|t| t.path).collect();
                if !paths.is_empty() {
                    crate::transfers::download(&d, paths);
                }
            });
            download.enabled = crate::transfers::running().is_none();
            items.push(download);
        }
    }
    items
}

/// A group's tracks, found as its menu's item is picked (a folder's are found among all the library's folders).
pub type Ids = Rc<dyn Fn() -> Vec<i64>>;

/// A group of tracks' (an artist's, an album's, a folder's, a playlist's): Play, Shuffle, Play next, Add to queue; a
/// local group's also Add to playlist, Send to (Konrul), and an album's (`album`) Edit album where Tını writes all its
/// tracks' tags.
#[kompozable]
pub fn group_items(ids: Ids, device: Option<String>, album: bool) -> Vec<Item> {
    let (i1, i2, i3, i4) = (ids.clone(), ids.clone(), ids.clone(), ids.clone());
    let (d1, d2, d3, d4) = (device.clone(), device.clone(), device.clone(), device.clone());
    let mut items = vec![
        item(string_resource(Res::string::play()), icons::play(), move || crate::ui::detail::play_all(d1.as_deref(), &i1(), false)),
        item(string_resource(Res::string::shuffle()), icons::shuffle(), move || crate::ui::detail::play_all(d2.as_deref(), &i2(), true)),
        item(string_resource(Res::string::play_next()), icons::list_ordered(), move || {
            let ids = i3();
            know(&d3, &ids);
            player().play_next(&ids);
            drain_notices();
        }),
        item(string_resource(Res::string::add_to_queue()), icons::list_plus(), move || {
            let ids = i4();
            know(&d4, &ids);
            player().add(&ids);
            drain_notices();
        }),
    ];
    if device.is_none() {
        let i5 = ids.clone();
        items.push(item(string_resource(Res::string::add_to_playlist_menu()), icons::list_plus(), move || {
            crate::ui::add_to_playlist::open_picker(i5());
        }));
        // (sent through Konrul, as a track is: there must be a device to send to; one transfer at a time)
        if crate::ui::send::can_send() {
            let i7 = ids.clone();
            let mut send = item(string_resource(Res::string::send_to()), icons::paper_plane(), move || crate::ui::send::send(i7()));
            send.enabled = crate::transfers::running().is_none();
            items.push(send);
        }
        let lib = crate::library::library();
        if album && ids().iter().all(|id| lib.get(*id).is_some_and(crate::tags::may_edit)) {
            items.push(item(string_resource(Res::string::edit_album()), icons::pencil(), move || {
                crate::ui::tag_editor::open_editor(ids());
            }));
        }
    }
    items
}

/// `ids` as a group's [`Ids`].
pub fn these(ids: Vec<i64>) -> Ids {
    Rc::new(move || ids.clone())
}

/// A queued track's (the `index`th): Play (from it), Remove from queue.
#[kompozable]
pub fn queue_items(index: usize) -> Vec<Item> {
    vec![
        item(string_resource(Res::string::play()), icons::play(), move || {
            crate::remote::controller::jump(index);
            drain_notices();
        }),
        item(string_resource(Res::string::remove_from_queue()), icons::trash(), move || {
            player().remove(index);
            drain_notices();
        }),
    ]
}

/// An icon of the platform's menu, drawn in the color it draws its texts in (its own where it says none).
struct MenuIcon {
    vector: VectorPainter,
    tint: Option<ColorFilter>,
}

impl Painter for MenuIcon {
    fn intrinsic_size(&self) -> Size {
        self.vector.intrinsic_size()
    }
    fn on_draw(&self, scope: &mut kompoz::ui::draw::DrawScope<'_>) {
        let size = scope.size();
        self.vector.draw(scope, size, 1.0, self.tint.as_ref());
    }
}

/// How the platform's menu draws icons: at the screen's density, in its text color.
#[derive(Clone, Copy)]
struct MenuLook {
    density: Density,
    tint: Option<ColorFilter>,
}

#[kompozable]
fn menu_look() -> MenuLook {
    let tint = LocalPlatformContextMenu
        .current()
        .content_color(kompoz::ui::context_menu::PlatformContextMenuStyle::Menu)
        .map(|color| ColorFilter::tint(color, BlendMode::SrcIn));
    MenuLook { density: LocalDensity.current(), tint }
}
