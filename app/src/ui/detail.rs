//! An album's, an artist's or a folder's page: its name (an album's cover), "Play" and "Shuffle", and its tracks.
//! The phone's, or another device's artist or album (from that device's catalog). A local album whose tags Tını
//! writes has a menu to edit them.

use crate::Res;
use crate::library::Catalog;
use crate::player::player;
use crate::remote::remote_tracks;
use crate::ui::icons;
use crate::ui::tip::Tip;
use crate::ui::lists::{BIG_COVER_PX, Cover, FolderLine, Tracks, artist_counts, folder_name, track_count};
use crate::ui::glass::{menu_shape, overlay_glass};
use crate::ui::shell::{BackBar, Screen, drain_notices};
use kompoz::prelude::*;
use std::rc::Rc;
use std::sync::Arc;

/// Plays `ids` (of `device`, another device's, if any: made known to the player first) in order from the first, or
/// shuffled from one picked at random.
pub fn play_all(device: Option<&str>, ids: &[i64], shuffle: bool) {
    if ids.is_empty() {
        return;
    }
    let there = crate::remote::controller::play_here();
    let p = player();
    if let Some(d) = device {
        p.know(remote_tracks(d, ids));
    }
    if p.shuffle() != shuffle {
        p.set_shuffle(shuffle);
    }
    let start = if shuffle {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        now as usize % ids.len()
    } else {
        0
    };
    if there {
        p.queue_list(ids.to_vec(), start);
        crate::remote::controller::play_there(p);
    } else {
        p.play_list(ids.to_vec(), start);
    }
    drain_notices();
}

/// What a page shows.
struct Page {
    title: String,
    subtitle: String,
    ids: Rc<Vec<i64>>,
    /// An album's: its id and a track's uri (its cover).
    cover: Option<(i64, String)>,
    /// A desktop folder's sub-folders (each its library path and how many tracks it holds), over its tracks.
    folders: Vec<(String, usize)>,
    /// What "Play" and "Shuffle" (and adding, sending) take: `ids`, but a desktop folder's every track under it.
    plays: Rc<Vec<i64>>,
}

/// The page of `screen` (an artist, an album or a folder; a device's artist or album), from `cat`. One gone from the
/// catalog shows empty.
#[kompozable]
pub fn Detail(screen: Screen, cat: Catalog, wide: bool) {
    let v = cat.views.clone();
    let page = match &screen {
        Screen::Album(id) | Screen::DeviceAlbum(_, id) => v.albums.iter().find(|a| a.id == *id).map(|a| Page {
            title: match &a.title {
                Some(t) => t.clone(),
                None => string_resource(Res::string::unknown_album()),
            },
            subtitle: {
                let artist = match &a.artist {
                    Some(n) => n.clone(),
                    None => string_resource(Res::string::unknown_artist()),
                };
                string_resource_formatted(Res::string::subtitle_pair(), &[&artist, &track_count(a.track_ids.len())])
            },
            ids: Rc::new(a.track_ids.clone()),
            cover: a.track_ids.first().and_then(|t| cat.lib.get(*t).map(|t| (a.id, t.uri.clone()))),
            folders: Vec::new(),
            plays: Rc::new(a.track_ids.clone()),
        }),
        Screen::Artist(name) | Screen::DeviceArtist(_, name) => v.artists.iter().find(|a| a.name == *name).map(|a| Page {
            title: match &a.name {
                Some(n) => n.clone(),
                None => string_resource(Res::string::unknown_artist()),
            },
            subtitle: artist_counts(a),
            ids: Rc::new(a.track_ids.clone()),
            cover: None,
            folders: Vec::new(),
            plays: Rc::new(a.track_ids.clone()),
        }),
        // (the desktop's: browsed down from an added folder, its sub-folders over its own tracks)
        Screen::Folder(path) if crate::ui::folders::browses_added() => {
            let b = crate::ui::folders::browse(&v.folders, path);
            let shown = format!("/{path}");
            Some(Page {
                title: folder_name(path),
                // (every track under it, as the row that opened it counts)
                subtitle: string_resource_formatted(Res::string::subtitle_pair(), &[&shown, &track_count(b.all.len())]),
                ids: Rc::new(b.tracks),
                cover: None,
                folders: b.folders,
                plays: Rc::new(b.all),
            })
        }
        Screen::Folder(path) => v.folders.iter().find(|f| f.path == *path).map(|f| Page {
            title: folder_name(&f.path),
            subtitle: string_resource_formatted(Res::string::subtitle_pair(), &[&f.path, &track_count(f.track_ids.len())]),
            ids: Rc::new(f.track_ids.clone()),
            cover: None,
            folders: Vec::new(),
            plays: Rc::new(f.track_ids.clone()),
        }),
        _ => None,
    };
    let numbers = matches!(screen, Screen::Album(_) | Screen::DeviceAlbum(..));
    let device = cat.device.clone();
    let state = remember_lazy_list_state();
    Column(modifier = Modifier.fill_max_size(), content = move || {
        // (a local page's tracks can be sent; another device's are not on this phone)
        let send: Option<Rc<dyn Fn()>> = match (&device, &page) {
            (None, Some(p)) => {
                let ids = p.plays.clone();
                // (an album whose every track's tags Tını writes can be edited)
                let editable = matches!(screen, Screen::Album(_))
                    && !ids.is_empty()
                    && ids.iter().all(|id| cat.lib.get(*id).is_some_and(crate::tags::may_edit));
                Some(Rc::new(move || {
                    crate::ui::add_to_playlist::AddAllButton(ids.clone());
                    crate::ui::send::SendButton(ids.clone());
                    if editable {
                        AlbumMenu(ids.clone());
                    }
                }))
            }
            _ => None,
        };
        BackBar(String::new(), actions = send);
        let Some(page) = page.as_ref() else { return };
        let ids = page.ids.clone();
        let (title, subtitle, cover, play_ids) = (page.title.clone(), page.subtitle.clone(), page.cover.clone(), page.plays.clone());
        let d = device.clone();
        let folders = Rc::new(page.folders.clone());
        let header: Rc<dyn Fn()> = Rc::new(move || {
            let (title, subtitle, cover, play_ids, d, folders) =
                (title.clone(), subtitle.clone(), cover.clone(), play_ids.clone(), d.clone(), folders.clone());
            Column(modifier = Modifier.fill_max_width(), content = move || {
                DetailHeader(title.clone(), subtitle.clone(), cover.clone(), play_ids.clone(), d.clone(), wide);
                for (path, count) in folders.iter() {
                    let (path, count) = (path.clone(), *count);
                    key(&path.clone(), move || FolderLine(folder_name(&path), count, path.clone()));
                }
            });
        });
        Tracks(cat.clone(), state.clone(), ids, numbers, crate::ui::shell::page_bottom(), header);
    });
}

/// An album page's overflow menu: Edit album.
#[kompozable]
fn AlbumMenu(ids: Rc<Vec<i64>>) {
    let open = remember(|| mutable_state_of(false));
    Box(content = move || {
        let (opener, shut, menu, ids) = (open.clone(), open.clone(), open.clone(), ids.clone());
        let name = string_resource(Res::string::more_options());
        Tip(name.clone(), move || {
            let (opener, name) = (opener.clone(), name.clone());
            IconButton(
                modifier = Modifier.test_tag("album_menu"),
                on_click = move || opener.set(true),
                content = move || VectorIcon(icons::more_vertical(), Some(name.clone())),
            );
        });
        DropdownMenu(
            container_color = Color::Transparent, shadow_elevation = 0.dp(), tonal_elevation = 0.dp(), modifier = overlay_glass(Modifier, menu_shape()), shape = Arc::new(menu_shape()),
            expanded = open.get(), on_dismiss_request = move || shut.set(false), content = move || {
            let (menu, ids) = (menu.clone(), ids.clone());
            DropdownMenuItem(
                text = || Text(string_resource(Res::string::edit_album())),
                leading_icon = Some(Rc::new(|| VectorIcon(icons::pencil(), None)) as Rc<dyn Fn()>),
                on_click = move || {
                    menu.set(false);
                    crate::ui::tag_editor::open_editor(ids.to_vec());
                },
            );
        });
    });
}

/// The page's top: the cover (an album's), the name, what it holds, and its buttons (playing its tracks, `device`'s
/// for another device's).
#[kompozable]
pub fn DetailHeader(title: String, subtitle: String, cover: Option<(i64, String)>, ids: Rc<Vec<i64>>, device: Option<String>, wide: bool) {
    let art: Option<Rc<dyn Fn()>> = cover.map(|(album_id, uri)| {
        Rc::new(move || {
            let side = if wide { 260.dp() } else { 220.dp() };
            Cover(album_id, uri.clone(), BIG_COVER_PX, Modifier.size(side), 16.dp());
        }) as Rc<dyn Fn()>
    });
    DetailHeaderArt(title, subtitle, art, ids, device);
}

/// `DetailHeader` with its picture drawn by `art` (a playlist's, which isn't one album's cover).
#[kompozable]
pub fn DetailHeaderArt(title: String, subtitle: String, art: Option<Rc<dyn Fn()>>, ids: Rc<Vec<i64>>, device: Option<String>) {
    Column(
        modifier = Modifier.fill_max_width().padding_sides(start = 24.dp(), end = 24.dp(), bottom = 12.dp()),
        horizontal_alignment = Alignment::CenterHorizontally,
        content = move || {
            if let Some(art) = art.clone() {
                art();
                Spacer(modifier = Modifier.height(16.dp()));
            }
            Text(
                title.clone(),
                style = MaterialTheme::typography().headline_medium,
                text_align = TextAlign::Center,
                max_lines = 2,
                overflow = TextOverflow::Ellipsis,
            );
            Text(
                subtitle.clone(),
                style = MaterialTheme::typography().body_large,
                color = MaterialTheme::color_scheme().on_surface_variant,
                text_align = TextAlign::Center,
                modifier = Modifier.padding_sides(top = 4.dp(), bottom = 16.dp()),
            );
            let (a, b) = (ids.clone(), ids.clone());
            let device = device.clone();
            Row(horizontal_arrangement = Arrangement::spaced_by(12.dp()), content = move || {
                let (a, b) = (a.clone(), b.clone());
                let (da, db) = (device.clone(), device.clone());
                Button(on_click = move || play_all(da.as_deref(), &a, false), content = || {
                    VectorIcon(icons::play(), None, modifier = Modifier.size(20.dp()));
                    Spacer(modifier = Modifier.width(8.dp()));
                    Text(string_resource(Res::string::play()));
                });
                FilledTonalButton(on_click = move || play_all(db.as_deref(), &b, true), content = || {
                    VectorIcon(icons::shuffle(), None, modifier = Modifier.size(20.dp()));
                    Spacer(modifier = Modifier.width(8.dp()));
                    Text(string_resource(Res::string::shuffle()));
                });
            });
        },
    );
}
