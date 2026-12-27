//! Now playing: the current track's large cover, title, artist, album (another device's: which one) and format, the seek bar with its times, and
//! the controls (previous, play/pause, next, shuffle, repeat: off → all → one). The queue's button opens it. Side by
//! side in a wide window. Over the track's cover, blurred to the screen's edges, when it has one. While the music
//! plays on another device's Tını, the track, the position and play/pause/next/previous/seek are the remote's
//! ([`controller`]), with a line saying where it plays (or that it is waiting for approval, or lost).

use crate::Res;
use crate::player::player;
use crate::remote::controller::{self, Output, device_name};
use crate::library::cover_path;
use crate::ui::icons;
use crate::ui::tip::Tip;
use crate::ui::lists::{BIG_COVER_PX, Cover};
use crate::ui::mini_player::{PlayPauseIcon, artist_or_unknown, play_pause_name};
use crate::ui::seek_bar::SeekBar;
use crate::ui::shell::{BackBar, Screen, drain_notices, push};
use kompoz::prelude::*;
use std::rc::Rc;
use tini_library::{Repeat, Track};

/// The repeat after `r` (a tap on its button).
pub fn next_repeat(r: Repeat) -> Repeat {
    match r {
        Repeat::Off => Repeat::All,
        Repeat::All => Repeat::One,
        Repeat::One => Repeat::Off,
    }
}

/// Does `f` on the player, then tells what it has to (a track skipped).
fn act(f: impl Fn(&crate::player::Player)) {
    f(player());
    drain_notices();
}

/// Does `f` (a control that goes to the remote while there is one), then tells what the player has to.
fn steer(f: impl Fn()) {
    f();
    drain_notices();
}

#[kompozable]
pub fn NowPlaying(wide: bool) {
    let current = controller::current();
    let ground = current.clone();
    Box(modifier = Modifier.fill_max_size(), content = move || {
        if let Some(t) = ground.clone() {
            Backdrop(t.album_id, t.uri.clone());
        }
        Page(current.clone(), wide);
    });
}

/// The cover of `album_id`, if it has one, blurred past reading and filling the screen under a scrim (the theme's
/// surface: the text over it keeps its contrast). None: the shell's ground shows, as on the other screens. Looked at
/// again when a cover lands.
#[kompozable]
fn Backdrop(album_id: i64, uri: String) {
    let Some(path) = cover_path(album_id, &uri, BIG_COVER_PX) else { return };
    let scrim = MaterialTheme::color_scheme().surface.copy(alpha = 0.55);
    Box(modifier = Modifier.fill_max_size().test_tag("np_backdrop"), content = move || {
        AsyncImage(
            path.to_string_lossy().to_string(),
            None,
            modifier = Modifier.fill_max_size().blur(64.dp()),
            content_scale = ContentScale::Crop,
        );
        Box(modifier = Modifier.fill_max_size().background(scrim));
    });
}

/// The screen over its ground.
#[kompozable]
fn Page(current: Option<Track>, wide: bool) {
    Column(modifier = Modifier.fill_max_size(), content = move || {
        // (a local track only: another device's isn't on this phone)
        let local = current.as_ref().filter(|_| player().current_device().is_none()).map(|t| t.id);
        let actions: Rc<dyn Fn()> = Rc::new(move || {
            if let Some(id) = local {
                crate::ui::send::SendButton(Rc::new(vec![id]));
            }
            let queue = string_resource(Res::string::queue());
            Tip(queue.clone(), move || {
                let queue = queue.clone();
                IconButton(
                    on_click = || push(Screen::Queue),
                    content = move || VectorIcon(icons::list_ordered(), Some(queue.clone())),
                );
            });
        });
        BackBar(string_resource(Res::string::now_playing()), actions = Some(actions));
        // (the queue emptied: nothing to show)
        let Some(t) = current.clone() else { return };
        let body = Modifier.fill_max_width().weight(1.0).window_insets_padding(WindowInsets::navigation_bars());
        if wide {
            Row(
                modifier = body.padding_hv(32.dp(), 16.dp()),
                vertical_alignment = Alignment::CenterVertically,
                horizontal_arrangement = Arrangement::spaced_by(40.dp()),
                content = move || {
                    let t = t.clone();
                    Box(modifier = Modifier.weight(1.0), content_alignment = Alignment::Center, content = move || {
                        BigCover(t.clone(), Modifier.width_in(max = 420.dp()).fill_max_width());
                    });
                    let t = t.clone();
                    Column(modifier = Modifier.weight(1.0), content = move || Details(t.clone()));
                },
            );
        } else {
            Column(
                modifier = body.padding_hv(24.dp(), 8.dp()),
                horizontal_alignment = Alignment::CenterHorizontally,
                vertical_arrangement = Arrangement::SpaceEvenly,
                content = move || {
                    BigCover(t.clone(), Modifier.width_in(max = 380.dp()).fill_max_width());
                    let t = t.clone();
                    Column(modifier = Modifier.fill_max_width(), content = move || Details(t.clone()));
                },
            );
        }
    });
}

#[kompozable]
fn BigCover(t: Track, modifier: Modifier) {
    Cover(t.album_id, t.uri.clone(), BIG_COVER_PX, modifier.aspect_ratio(1.0), 24.dp());
}

/// The track's names and format, the seek bar, the controls.
#[kompozable]
fn Details(t: Track) {
    let colors = MaterialTheme::color_scheme();
    let typography = MaterialTheme::typography();
    Text(t.title.clone(), style = typography.headline_small, max_lines = 2, overflow = TextOverflow::Ellipsis);
    Text(
        artist_or_unknown(&t.artist),
        style = typography.title_medium,
        color = colors.primary,
        max_lines = 1,
        overflow = TextOverflow::Ellipsis,
        modifier = Modifier.padding_sides(top = 4.dp()),
    );
    let album = match t.album.as_deref().filter(|a| !a.is_empty()) {
        Some(a) => a.to_string(),
        None => string_resource(Res::string::unknown_album()),
    };
    Text(album, style = typography.body_medium.clone(), color = colors.on_surface_variant, max_lines = 1, overflow = TextOverflow::Ellipsis);
    if let Some(device) = player().current_device() {
        Text(
            string_resource_formatted(Res::string::playing_from(), &[&device_name(&device)]),
            style = typography.body_medium.clone(),
            color = colors.on_surface_variant,
            max_lines = 1,
            overflow = TextOverflow::Ellipsis,
        );
    }
    if let Output::Remote { device, lost, pending, .. } = controller::output() {
        let line = if lost {
            string_resource(Res::string::connection_lost())
        } else if pending {
            string_resource_formatted(Res::string::waiting_approval(), &[&device_name(&device)])
        } else {
            string_resource_formatted(Res::string::playing_on(), &[&device_name(&device)])
        };
        Text(
            line,
            style = typography.body_medium,
            color = if lost { colors.error } else { colors.primary },
            max_lines = 1,
            overflow = TextOverflow::Ellipsis,
            modifier = Modifier.test_tag("remote_line"),
        );
    }
    Text(
        t.format_line(),
        style = typography.label_medium,
        color = colors.on_secondary_container,
        modifier = Modifier.padding_sides(top = 12.dp())
            .clip(RoundedCornerShape(8.dp()))
            .background(colors.secondary_container)
            .padding_hv(8.dp(), 3.dp()),
    );
    SeekBar(Modifier.fill_max_width().padding_sides(top = 16.dp()));
    Controls();
}

/// Shuffle, previous, play/pause, next, repeat.
#[kompozable]
fn Controls() {
    let p = player();
    let (playing, shuffle, repeat) = (controller::is_playing(), p.shuffle(), p.repeat());
    let colors = MaterialTheme::color_scheme();
    let tint = move |on: bool| if on { colors.primary } else { colors.on_surface_variant };
    Row(
        modifier = Modifier.fill_max_width().padding_sides(top = 8.dp()),
        horizontal_arrangement = Arrangement::SpaceBetween,
        vertical_alignment = Alignment::CenterVertically,
        content = move || {
            let name = string_resource(Res::string::shuffle());
            Tip(name.clone(), move || {
                let name = name.clone();
                IconToggleButton(checked = shuffle, on_checked_change = |on: bool| act(|p| p.set_shuffle(on)), content = move || {
                    VectorIcon(icons::shuffle(), Some(name.clone()), tint = tint(shuffle));
                });
            });
            let name = string_resource(Res::string::previous());
            Tip(name.clone(), move || {
                let name = name.clone();
                IconButton(on_click = || steer(controller::previous), modifier = Modifier.size(56.dp()), content = move || {
                    VectorIcon(icons::skip_back(), Some(name.clone()), modifier = Modifier.size(36.dp()));
                });
            });
            let name = play_pause_name(playing);
            Tip(name.clone(), move || {
                let name = name.clone();
                FilledIconButton(on_click = || steer(controller::toggle), modifier = Modifier.size(72.dp()), content = move || {
                    PlayPauseIcon(playing, 36.dp(), name.clone());
                });
            });
            let name = string_resource(Res::string::next());
            Tip(name.clone(), move || {
                let name = name.clone();
                IconButton(on_click = || steer(controller::next), modifier = Modifier.size(56.dp()), content = move || {
                    VectorIcon(icons::skip_forward(), Some(name.clone()), modifier = Modifier.size(36.dp()));
                });
            });
            let (icon, label) = match repeat {
                Repeat::Off => (icons::repeat(), Res::string::repeat_off()),
                Repeat::All => (icons::repeat(), Res::string::repeat_all()),
                Repeat::One => (icons::repeat_one(), Res::string::repeat_one()),
            };
            let name = string_resource(label);
            Tip(name.clone(), move || {
                let (icon, name) = (icon.clone(), name.clone());
                IconButton(
                    on_click = move || act(|p| p.set_repeat(next_repeat(p.repeat()))),
                    modifier = Modifier.test_tag("repeat"),
                    content = move || VectorIcon(icon.clone(), Some(name.clone()), tint = tint(repeat != Repeat::Off)),
                );
            });
        },
    );
}
