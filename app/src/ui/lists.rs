//! The library's lists: the rows of artists, tracks and folders, the albums' grid of covers, a cover's thumbnail.
//! Lazy (only the rows in view are composed: a library can hold 20 000 tracks), sorted once per read
//! ([`crate::library::views`]). The artists, albums and tracks show a [`Catalog`]: the phone's library, or another
//! device's music (its page's, under its own bar: no big title, its pages its own screens). A track Tını can't play (a format not supported yet, or an AAC file known to fail)
//! is greyed with its reason, and a tap says it instead of playing.

use crate::Res;
use crate::library::{Catalog, cover_path, library, status, views};
use crate::player::player;
use crate::remote::remote_tracks;
use crate::ui::icons;
use crate::ui::row_menu::{Ids, Item, RowMenuView, group_items, remember_row_menu, right_click, these, track_items};
use crate::ui::shell::{Message, Screen, drain_notices, notify, push};
use kompoz::prelude::*;
use std::collections::HashSet;
use std::rc::Rc;
use tini_library::{Album, Artist, Folder, Format, Track};

/// A row's cover, in pixels (rows are 48 dp).
pub const ROW_COVER_PX: u32 = 192;
/// A grid cell's or a page's cover, in pixels.
pub const BIG_COVER_PX: u32 = 512;

/// The tracks known to fail (read again as the player moves on: a failure adds one).
#[kompozable]
pub fn known_bad() -> Rc<HashSet<i64>> {
    let revision = player().revision();
    remember_keyed(revision, || Rc::new(player().known_unplayable()))
}

/// Why `t` can't be played, as the format's label (`None`: a format Tını doesn't know); `None` outside if it can.
pub fn unsupported(t: &Track, bad: &HashSet<i64>) -> Option<Option<&'static str>> {
    let format = t.format();
    if bad.contains(&t.id) {
        // (an AAC file that fails is ALAC in an .m4a that MediaStore calls AAC)
        return Some(Some(if format == Format::Aac { Format::Alac.label() } else { format.label() }));
    }
    if t.playable() {
        return None;
    }
    Some((format != Format::Other).then(|| format.label()))
}

/// The text of a format not supported yet (`None`: an unknown one).
#[kompozable]
pub fn not_supported_text(label: Option<&'static str>) -> String {
    let name = match label {
        Some(l) => l.to_string(),
        None => string_resource(Res::string::format_unknown()),
    };
    string_resource_formatted(Res::string::not_supported_yet(), &[&name])
}

/// A tap on the track at `index` of `ids` (tracks of `cat`): plays the list from it, or says why it can't. Another
/// device's tracks are made known to the player first.
pub fn tap_track(cat: &Catalog, ids: &[i64], index: usize, bad: &HashSet<i64>) {
    let Some(t) = ids.get(index).and_then(|id| cat.lib.get(*id)) else { return };
    if let Some(label) = unsupported(t, bad) {
        notify(Message::NotSupported(label));
        return;
    }
    // (the music on another device: it goes there, which stays the output)
    let there = crate::remote::controller::play_here();
    if let Some(device) = &cat.device {
        player().know(remote_tracks(device, ids));
    }
    if there {
        player().queue_list(ids.to_vec(), index);
        crate::remote::controller::play_there(player());
    } else {
        player().play_list(ids.to_vec(), index);
    }
    drain_notices();
}

/// An album's cover from the disk cache (asked for when missing; a note while there is none).
#[kompozable]
pub fn Cover(album_id: i64, uri: String, px: u32, modifier: Modifier, corner: Dp) {
    let path = cover_path(album_id, &uri, px);
    let colors = MaterialTheme::color_scheme();
    Box(
        modifier = modifier.clip(RoundedCornerShape(corner)).background(colors.surface_container_high),
        content_alignment = Alignment::Center,
        content = move || match path.clone() {
            Some(p) => AsyncImage(
                p.to_string_lossy().to_string(),
                None,
                modifier = Modifier.fill_max_size(),
                content_scale = ContentScale::Crop,
            ),
            None => VectorIcon(icons::music_note(), None, tint = colors.on_surface_variant),
        },
    );
}

/// A list's title and what it holds, at its top (scrolling with it), clear of the top's buttons.
#[kompozable]
pub fn ListHeader(title: String, subtitle: String, inset: Dp) {
    Column(
        modifier = Modifier.fill_max_width().window_insets_padding(WindowInsets::status_bars()).padding_sides(
            start = inset,
            top = 64.dp(),
            end = inset,
            bottom = 12.dp()
        ),
        content = move || {
            Text(title.clone(), style = MaterialTheme::typography().display_small);
            Text(
                subtitle.clone(),
                style = MaterialTheme::typography().body_large,
                color = MaterialTheme::color_scheme().on_surface_variant,
                modifier = Modifier.padding_sides(top = 4.dp()),
            );
        },
    );
}

/// A list's header: the big title over its counts (the phone's library), or only the counts under a device's bar.
#[kompozable]
fn CatalogHeader(device: bool, title: String, subtitle: String, inset: Dp) {
    if !device {
        ListHeader(title, subtitle, inset);
        return;
    }
    Text(
        subtitle,
        style = MaterialTheme::typography().body_large,
        color = MaterialTheme::color_scheme().on_surface_variant,
        modifier = Modifier.padding_sides(start = inset, top = 8.dp(), end = inset, bottom = 8.dp()),
    );
}

/// A row's two lines and what leads it.
#[kompozable]
pub fn RowBody(title: String, subtitle: String, leading: impl Fn() + 'static) {
    Row(
        modifier = Modifier.fill_max_width().padding_hv(16.dp(), 8.dp()),
        vertical_alignment = Alignment::CenterVertically,
        horizontal_arrangement = Arrangement::spaced_by(16.dp()),
        content = move || {
            leading();
            let (title, subtitle) = (title.clone(), subtitle.clone());
            Column(modifier = Modifier.weight(1.0), content = move || {
                Text(title.clone(), max_lines = 1, overflow = TextOverflow::Ellipsis);
                Text(
                    subtitle.clone(),
                    style = MaterialTheme::typography().body_medium,
                    color = MaterialTheme::color_scheme().on_surface_variant,
                    max_lines = 1,
                    overflow = TextOverflow::Ellipsis,
                );
            });
        },
    );
}

/// An icon in a 48 dp circle (artists, folders).
#[kompozable]
pub fn RoundIcon(icon: ImageVector) {
    let colors = MaterialTheme::color_scheme();
    Box(
        modifier = Modifier.size(48.dp()).clip(CircleShape).background(colors.secondary_container),
        content_alignment = Alignment::Center,
        content = move || VectorIcon(icon.clone(), None, tint = colors.on_secondary_container),
    );
}

/// "artist · album" (the unknown artist's name where there is none).
#[kompozable]
fn artist_line(t: &Track) -> String {
    let artist = match t.artist.as_deref().filter(|a| !a.is_empty()) {
        Some(a) => a.to_string(),
        None => string_resource(Res::string::unknown_artist()),
    };
    match t.album.as_deref().filter(|a| !a.is_empty()) {
        Some(album) => string_resource_formatted(Res::string::subtitle_pair(), &[&artist, &album]),
        None => artist,
    }
}

/// A track: its cover (or its number on an album's page), title, and artist and album; greyed with the reason if
/// Tını can't play it. A long press or a right click opens its menu (`row_menu::track_items`).
#[kompozable]
pub fn TrackRow(t: Track, bad: Rc<HashSet<i64>>, number: Option<u32>, on_click: Rc<dyn Fn()>) {
    let why = unsupported(&t, &bad);
    let subtitle = match why {
        Some(label) => not_supported_text(label),
        None => artist_line(&t),
    };
    let menu = remember_row_menu();
    let menu_too = why.is_none();
    let device = tini_konrul::parse_remote_uri(&t.uri).map(|(d, _)| d);
    let items = Rc::new(if menu_too { track_items(t.id, device) } else { Vec::new() });
    let opener = menu.clone();
    let on_long_click: Option<Rc<dyn Fn()>> = match menu_too {
        false => None,
        true => Some(Rc::new(move || opener.open_under())),
    };
    let modifier = right_click(Modifier.fill_max_width(), &menu, items.clone());
    let mut modifier = modifier.combined_clickable(on_long_click = on_long_click, on_click = move || on_click());
    if why.is_some() {
        modifier = modifier.test_tag("unsupported").alpha(0.45);
    }
    let (album_id, uri) = (t.album_id, t.uri.clone());
    Box(modifier = modifier, content = move || {
        let uri = uri.clone();
        RowBody(t.title.clone(), subtitle.clone(), move || match number {
            Some(n) => Box(modifier = Modifier.size(48.dp()), content_alignment = Alignment::Center, content = move || {
                let shown = if n > 0 { n.to_string() } else { String::new() };
                Text(shown, color = MaterialTheme::color_scheme().on_surface_variant);
            }),
            None => Cover(album_id, uri.clone(), ROW_COVER_PX, Modifier.size(48.dp()), 8.dp()),
        });
        RowMenuView(menu.clone(), items.clone());
    });
}

#[kompozable]
fn artist_name(name: &Option<String>) -> String {
    match name {
        Some(n) => n.clone(),
        None => string_resource(Res::string::unknown_artist()),
    }
}

#[kompozable]
fn album_title(title: &Option<String>) -> String {
    match title {
        Some(n) => n.clone(),
        None => string_resource(Res::string::unknown_album()),
    }
}

/// "N albums · M tracks".
#[kompozable]
pub fn artist_counts(a: &Artist) -> String {
    let (albums, tracks) = (a.album_count as i32, a.track_ids.len() as i32);
    let albums = plural_string_resource_formatted(Res::plurals::album_count(), albums, &[&albums]);
    let tracks = plural_string_resource_formatted(Res::plurals::track_count(), tracks, &[&tracks]);
    string_resource_formatted(Res::string::subtitle_pair(), &[&albums, &tracks])
}

#[kompozable]
pub fn track_count(n: usize) -> String {
    let n = n as i32;
    plural_string_resource_formatted(Res::plurals::track_count(), n, &[&n])
}

/// An artist: the name and what it holds; a tap opens its page (`device`'s artist page for another device's).
#[kompozable]
pub fn ArtistRow(a: Artist, device: Option<String>) {
    let name = artist_name(&a.name);
    let subtitle = artist_counts(&a);
    let screen = match device.clone() {
        Some(d) => Screen::DeviceArtist(d, a.name.clone()),
        None => Screen::Artist(a.name.clone()),
    };
    let menu = remember_row_menu();
    let items = Rc::new(group_items(these(a.track_ids.clone()), device, false));
    let modifier = right_click(Modifier.fill_max_width(), &menu, items.clone());
    Box(modifier = modifier.clickable(on_click = move || push(screen.clone())), content = move || {
        RowBody(name.clone(), subtitle.clone(), || RoundIcon(icons::user()));
        RowMenuView(menu.clone(), items.clone());
    });
}

/// A folder's name: its last part (the root's: the strings').
#[kompozable]
pub fn folder_name(path: &str) -> String {
    match path.rsplit('/').next().filter(|n| !n.is_empty()) {
        Some(n) => n.to_string(),
        None => string_resource(Res::string::root_folder()),
    }
}

#[kompozable]
fn FolderRow(f: Folder) {
    FolderLine(folder_name(&f.path), f.track_ids.len(), f.path.clone());
}

/// The tracks under library path `path`, as its page plays them.
fn folder_ids(path: String) -> Ids {
    Rc::new(move || {
        let v = views();
        if crate::ui::folders::browses_added() {
            crate::ui::folders::browse(&v.folders, &path).all
        } else {
            v.folders.iter().find(|f| f.path == path).map(|f| f.track_ids.clone()).unwrap_or_default()
        }
    })
}

/// A folder's row: `name`, how many tracks (`count`); a tap opens the page of the folder at library path `path`.
#[kompozable]
pub fn FolderLine(name: String, count: usize, path: String) {
    let subtitle = track_count(count);
    let menu = remember_row_menu();
    let mut list = group_items(folder_ids(path.clone()), None, false);
    // (Konrul's audio files pasted into this folder, where it has some to paste: the desktop's)
    if let Some(n) = crate::paste::available()
        && !path.is_empty()
    {
        let dir = format!("/{path}");
        let n = n as i32;
        list.push(Item {
            label: string_resource_formatted(Res::string::paste_from_konrul(), &[&n]),
            icon: icons::download(),
            enabled: true,
            run: Rc::new(move || crate::paste::paste_into(dir.clone())),
        });
    }
    let items = Rc::new(list);
    let modifier = right_click(Modifier.fill_max_width(), &menu, items.clone());
    Box(modifier = modifier.clickable(on_click = move || push(Screen::Folder(path.clone()))), content = move || {
        RowBody(name.clone(), subtitle.clone(), || RoundIcon(icons::folder()));
        RowMenuView(menu.clone(), items.clone());
    });
}

/// An album as a row (search's): its cover, title, and artist and tracks; a tap opens its page.
#[kompozable]
pub fn AlbumRow(a: Album) {
    let title = album_title(&a.title);
    let artist = artist_name(&a.artist);
    let subtitle = string_resource_formatted(Res::string::subtitle_pair(), &[&artist, &track_count(a.track_ids.len())]);
    let uri = a.track_ids.first().and_then(|id| library().get(*id).map(|t| t.uri.clone())).unwrap_or_default();
    let id = a.id;
    let menu = remember_row_menu();
    let items = Rc::new(group_items(these(a.track_ids.clone()), None, true));
    let modifier = right_click(Modifier.fill_max_width(), &menu, items.clone());
    Box(modifier = modifier.clickable(on_click = move || push(Screen::Album(id))), content = move || {
        let uri = uri.clone();
        RowBody(title.clone(), subtitle.clone(), move || {
            Cover(id, uri.clone(), ROW_COVER_PX, Modifier.size(48.dp()), 8.dp())
        });
        RowMenuView(menu.clone(), items.clone());
    });
}

/// An album's cell: its cover, title and artist; a tap opens its page.
#[kompozable]
fn AlbumCell(a: Album, cat: Catalog) {
    let title = album_title(&a.title);
    let artist = artist_name(&a.artist);
    let uri = a.track_ids.first().and_then(|id| cat.lib.get(*id).map(|t| t.uri.clone())).unwrap_or_default();
    let id = a.id;
    let screen = match &cat.device {
        Some(d) => Screen::DeviceAlbum(d.clone(), id),
        None => Screen::Album(id),
    };
    let menu = remember_row_menu();
    let items = Rc::new(group_items(these(a.track_ids.clone()), cat.device.clone(), cat.device.is_none()));
    let modifier = right_click(Modifier.fill_max_width(), &menu, items.clone());
    Box(modifier = modifier.clip(RoundedCornerShape(12.dp())).clickable(on_click = move || push(screen.clone())), content = move || {
    let (title, artist, uri) = (title.clone(), artist.clone(), uri.clone());
    Column(
        modifier = Modifier.fill_max_width(),
        content = move || {
            Cover(id, uri.clone(), BIG_COVER_PX, Modifier.fill_max_width().aspect_ratio(1.0), 12.dp());
            Text(
                title.clone(),
                max_lines = 1,
                overflow = TextOverflow::Ellipsis,
                style = MaterialTheme::typography().title_small,
                modifier = Modifier.padding_sides(start = 4.dp(), top = 8.dp(), end = 4.dp()),
            );
            Text(
                artist.clone(),
                max_lines = 1,
                overflow = TextOverflow::Ellipsis,
                style = MaterialTheme::typography().body_small,
                color = MaterialTheme::color_scheme().on_surface_variant,
                modifier = Modifier.padding_sides(start = 4.dp(), end = 4.dp(), bottom = 4.dp()),
            );
        },
    );
    RowMenuView(menu.clone(), items.clone());
    });
}

#[kompozable]
pub fn ArtistList(cat: Catalog, state: LazyListState, bottom: Dp) {
    let v = cat.views.clone();
    let title = string_resource(Res::string::tab_artists());
    let count = v.artists.len() as i32;
    let artists = plural_string_resource_formatted(Res::plurals::artist_count(), count, &[&count]);
    let subtitle = string_resource_formatted(Res::string::subtitle_pair(), &[&artists, &track_count(v.tracks.len())]);
    LazyColumn(
        modifier = Modifier.fill_max_size(),
        state = Some(state),
        content_padding = PaddingValues::new(0.dp(), 0.dp(), 0.dp(), bottom),
        content = move |this: &mut LazyListScope| {
            let (title, subtitle, c) = (title.clone(), subtitle.clone(), cat.device.is_some());
            this.item(content = move || CatalogHeader(c, title.clone(), subtitle.clone(), 24.dp()));
            let (keys, rows, device) = (v.clone(), v.clone(), cat.device.clone());
            this.items(
                v.artists.len() as i32,
                key = Some(Rc::new(move |i: i32| LazyKey::from(format!("a{:?}", keys.artists[i as usize].name)))),
                item_content = move |i: i32| ArtistRow(rows.artists[i as usize].clone(), device.clone()),
            );
        },
    );
}

/// The Folders tab: every folder with songs (Android's); the desktop's added folders, each by its own name in the
/// settings' order, to browse down from.
#[kompozable]
pub fn FolderList(state: LazyListState, bottom: Dp) {
    let _ = status().revision;
    let v = views();
    let title = string_resource(Res::string::tab_folders());
    let subtitle = track_count(v.tracks.len());
    if crate::ui::folders::browses_added() {
        let folders = crate::settings::get().folders;
        // (resolved on the disk once per change of the list, not on each read of the library)
        let named = remember_keyed(folders.clone(), || {
            let names = crate::ui::folders::root_names(&folders);
            Rc::new(folders.iter().map(|f| crate::ui::folders::library_path(f)).zip(names).collect::<Vec<_>>())
        });
        let roots: Rc<Vec<(String, String, usize)>> = Rc::new(
            named
                .iter()
                .map(|(path, name)| (name.clone(), path.clone(), crate::ui::folders::count_under(&v.folders, path)))
                .collect(),
        );
        LazyColumn(
            modifier = Modifier.fill_max_size(),
            state = Some(state),
            content_padding = PaddingValues::new(0.dp(), 0.dp(), 0.dp(), bottom),
            content = move |this: &mut LazyListScope| {
                let (title, subtitle) = (title.clone(), subtitle.clone());
                this.item(content = move || ListHeader(title.clone(), subtitle.clone(), 24.dp()));
                let (keys, rows) = (roots.clone(), roots.clone());
                this.items(
                    roots.len() as i32,
                    key = Some(Rc::new(move |i: i32| LazyKey::from(format!("r{i}/{}", keys[i as usize].1)))),
                    item_content = move |i: i32| {
                        let (name, path, count) = rows[i as usize].clone();
                        FolderLine(name, count, path)
                    },
                );
            },
        );
        return;
    }
    LazyColumn(
        modifier = Modifier.fill_max_size(),
        state = Some(state),
        content_padding = PaddingValues::new(0.dp(), 0.dp(), 0.dp(), bottom),
        content = move |this: &mut LazyListScope| {
            let (title, subtitle) = (title.clone(), subtitle.clone());
            this.item(content = move || ListHeader(title.clone(), subtitle.clone(), 24.dp()));
            let (keys, rows) = (v.clone(), v.clone());
            this.items(
                v.folders.len() as i32,
                key = Some(Rc::new(move |i: i32| LazyKey::from(format!("f{}", keys.folders[i as usize].path)))),
                item_content = move |i: i32| FolderRow(rows.folders[i as usize].clone()),
            );
        },
    );
}

/// The tracks of `ids` (of `cat`) as rows under a header; a tap plays `ids` from that track. `numbers`: the album's
/// track numbers in place of covers.
#[kompozable]
pub fn Tracks(
    cat: Catalog,
    state: LazyListState,
    ids: Rc<Vec<i64>>,
    numbers: bool,
    bottom: Dp,
    header: Rc<dyn Fn()>,
) {
    let bad = known_bad();
    let lib = cat.lib.clone();
    LazyColumn(
        modifier = Modifier.fill_max_size(),
        state = Some(state),
        content_padding = PaddingValues::new(0.dp(), 0.dp(), 0.dp(), bottom),
        content = move |this: &mut LazyListScope| {
            let header = header.clone();
            this.item(content = move || header());
            let (keys, rows, bad, lib, cat) = (ids.clone(), ids.clone(), bad.clone(), lib.clone(), cat.clone());
            this.items(
                ids.len() as i32,
                key = Some(Rc::new(move |i: i32| LazyKey::from(keys[i as usize]))),
                item_content = move |i: i32| {
                    let Some(t) = lib.get(rows[i as usize]).cloned() else { return };
                    let number = numbers.then_some(t.track);
                    let (ids, b, c) = (rows.clone(), bad.clone(), cat.clone());
                    let click: Rc<dyn Fn()> = Rc::new(move || tap_track(&c, &ids, i as usize, &b));
                    TrackRow(t, bad.clone(), number, click);
                },
            );
        },
    );
}

#[kompozable]
pub fn TrackList(cat: Catalog, state: LazyListState, bottom: Dp) {
    let v = cat.views.clone();
    let title = string_resource(Res::string::tab_tracks());
    let subtitle = track_count(v.tracks.len());
    let ids = remember_keyed(std::sync::Arc::as_ptr(&v) as usize, || Rc::new(v.tracks.clone()));
    let c = cat.device.is_some();
    let header: Rc<dyn Fn()> = Rc::new(move || CatalogHeader(c, title.clone(), subtitle.clone(), 24.dp()));
    Tracks(cat, state, ids, false, bottom, header);
}

#[kompozable]
pub fn AlbumGrid(cat: Catalog, state: LazyGridState, wide: bool, bottom: Dp) {
    let v = cat.views.clone();
    let title = string_resource(Res::string::tab_albums());
    let count = v.albums.len() as i32;
    let subtitle = plural_string_resource_formatted(Res::plurals::album_count(), count, &[&count]);
    LazyVerticalGrid(
        columns = if wide { GridCells::Adaptive(168.dp()) } else { GridCells::Fixed(2) },
        state = Some(state),
        modifier = Modifier.fill_max_size(),
        horizontal_arrangement = Arrangement::spaced_by(12.dp()),
        vertical_arrangement = Some(Arrangement::spaced_by(12.dp())),
        content_padding = PaddingValues::new(16.dp(), 0.dp(), 16.dp(), bottom),
        content = move |this: &mut LazyGridScope| {
            let (title, subtitle, c) = (title.clone(), subtitle.clone(), cat.device.is_some());
            this.item(
                key = Some(LazyKey::from("header".to_string())),
                span = Some(Rc::new(|s: &LazyGridItemSpanScope| GridItemSpan(s.max_line_span()))),
                content = move || CatalogHeader(c, title.clone(), subtitle.clone(), 8.dp()),
            );
            let (keys, cells, c) = (v.clone(), v.clone(), cat.clone());
            this.items(
                v.albums.len() as i32,
                key = Some(Rc::new(move |i: i32| LazyKey::from(keys.albums[i as usize].id))),
                item_content = move |i: i32| AlbumCell(cells.albums[i as usize].clone(), c.clone()),
            );
        },
    );
}
