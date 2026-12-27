//! A paired device's music: its name and a refresh in the bar, how far the loading got (or why it stopped), and its
//! artists, albums or tracks in the shared lists, picked with a segmented control. Its artists' and albums' pages
//! are the phone's pages showing the device's catalog.

use crate::Res;
use crate::konrul::{KonrulState, konrul_state};
use crate::remote::{DeviceLoader, device_catalog, device_music, refresh};
use crate::ui::detail::Detail;
use crate::ui::icons;
use crate::ui::tip::Tip;
use crate::ui::lists::{AlbumGrid, ArtistList, TrackList};
use crate::ui::shell::{BackBar, Screen};
use kompoz::prelude::*;
use std::rc::Rc;
use std::sync::OnceLock;
use tini_konrul::Reason;

/// Which of a device's lists shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Segment {
    Artists,
    Albums,
    Tracks,
}

const SEGMENTS: [Segment; 3] = [Segment::Artists, Segment::Albums, Segment::Tracks];

/// The segment showing (the app's: it stays while an album's page is over the device's).
fn segment_state() -> &'static MutableState<Segment> {
    static STATE: OnceLock<MutableState<Segment>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(Segment::Artists))
}

/// The device's name as Konrul gave it (none while it is unknown).
fn device_name(id: &str) -> String {
    match konrul_state() {
        KonrulState::Ready(list) => list.into_iter().find(|d| d.id == id).map(|d| d.name),
        _ => None,
    }
    .unwrap_or_default()
}

/// Why a device's music stopped loading, in the user's words.
#[kompozable]
fn reason_text(why: Reason) -> String {
    string_resource(match why {
        Reason::NotShared => Res::string::device_not_shared(),
        Reason::NoPermission => Res::string::device_no_permission(),
        Reason::Offline => Res::string::device_unreachable(),
        _ => Res::string::device_failed(),
    })
}

/// A device's page (by its Konrul id): its music, read on a worker the first time it opens in a run.
#[kompozable]
pub fn DevicePage(id: String, wide: bool) {
    DeviceLoader(id.clone());
    let name = device_name(&id);
    let music = device_music(&id);
    let cat = device_catalog(&id);
    let done = music.as_ref().is_some_and(|m| m.done);
    let segment = segment_state().get();
    let colors = MaterialTheme::color_scheme();
    // (what is said under the bar: how far the loading got, why it stopped, or that there is nothing)
    let line = match music.as_deref() {
        Some(m) if !m.done => {
            let (n, total) = (m.tracks.len() as i32, m.total as i32);
            Some(string_resource_formatted(Res::string::device_loading(), &[&n, &total]))
        }
        Some(m) => match m.error {
            Some(why) => Some(reason_text(why)),
            None if m.tracks.is_empty() => Some(string_resource(Res::string::device_no_music())),
            None => None,
        },
        None => None,
    };
    let artists = remember_lazy_list_state();
    let albums = remember_lazy_grid_state();
    let tracks = remember_lazy_list_state();
    Column(modifier = Modifier.fill_max_size(), content = move || {
        let again = id.clone();
        let actions: Rc<dyn Fn()> = Rc::new(move || {
            let (again, name) = (again.clone(), string_resource(Res::string::refresh()));
            Tip(name.clone(), move || {
                let (again, name) = (again.clone(), name.clone());
                IconButton(
                    on_click = move || refresh(&again),
                    enabled = done,
                    content = move || VectorIcon(icons::reload(), Some(name.clone())),
                );
            });
        });
        BackBar(name.clone(), actions = Some(actions));
        if let Some(text) = line.clone() {
            Text(
                text,
                style = MaterialTheme::typography().body_medium,
                color = colors.on_surface_variant,
                modifier = Modifier.fill_max_width().padding_hv(24.dp(), 4.dp()),
            );
        }
        SingleChoiceSegmentedButtonRow(
            modifier = Modifier.fill_max_width().padding_hv(16.dp(), 8.dp()),
            content = move |row| {
                for (i, each) in SEGMENTS.into_iter().enumerate() {
                    let label = match each {
                        Segment::Artists => Res::string::tab_artists(),
                        Segment::Albums => Res::string::tab_albums(),
                        Segment::Tracks => Res::string::tab_tracks(),
                    };
                    row.SegmentedButton(
                        segment == each,
                        move || segment_state().set(each),
                        SegmentedButtonDefaults.item_shape(i as i32, SEGMENTS.len() as i32),
                        icon = Some(Rc::new(|| {}) as Rc<dyn Fn()>),
                        label = move || Text(string_resource(label.clone()), text_align = TextAlign::Center),
                    );
                }
            },
        );
        let (cat, artists, albums, tracks) = (cat.clone(), artists.clone(), albums.clone(), tracks.clone());
        let bottom = crate::ui::shell::page_bottom();
        Box(modifier = Modifier.weight(1.0).fill_max_width(), content = move || {
            if music.is_none() {
                // (before the first page)
                Box(modifier = Modifier.fill_max_width().padding(32.dp()), content_alignment = Alignment::Center, content = || {
                    IndeterminateCircularProgressIndicator();
                });
                return;
            }
            let cat = cat.clone();
            match segment {
                Segment::Artists => ArtistList(cat, artists.clone(), bottom),
                Segment::Albums => AlbumGrid(cat, albums.clone(), wide, bottom),
                Segment::Tracks => TrackList(cat, tracks.clone(), bottom),
            }
        });
    });
}

/// A device's artist's or album's page ([`Screen::DeviceArtist`], [`Screen::DeviceAlbum`]), from its catalog.
#[kompozable]
pub fn DeviceDetail(screen: Screen, wide: bool) {
    let device = match &screen {
        Screen::DeviceArtist(d, _) | Screen::DeviceAlbum(d, _) => d.clone(),
        _ => return,
    };
    Detail(screen, device_catalog(&device), wide);
}
