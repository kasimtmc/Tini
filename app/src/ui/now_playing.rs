//! Now playing: the current track's large cover, title, artist, album (another device's: which one) and format, the seek bar with its times, and
//! the controls (previous, play/pause, next, shuffle, repeat: off → all → one). The queue's button opens it. Side by
//! side in a wide window. Over the track's cover, blurred to the screen's edges, when it has one. While the music
//! plays on another device's Tını, the track, the position and play/pause/next/previous/seek are the remote's
//! ([`controller`]), with a line saying where it plays (or that it is waiting for approval, or lost: then the controls
//! are dimmed). The output button (only for another device's track, that device having Tını, and while remote) opens
//! a menu of where the music plays: this device first, then the device, the current one marked; while the music plays
//! there, the menu also has that Tını's volume.

use crate::Res;
use crate::player::player;
use crate::remote::controller::{self, Output, device_name};
use crate::library::cover_path;
use crate::ui::icons;
use crate::ui::tip::Tip;
use crate::ui::lists::{BIG_COVER_PX, Cover};
use crate::ui::mini_player::{PlayPauseIcon, artist_or_unknown, play_pause_name};
use crate::ui::seek_bar::SeekBar;
use crate::ui::glass::{menu_shape, overlay_glass};
use crate::ui::shell::{BackBar, Screen, drain_notices, push};
use kompoz::prelude::*;
use std::rc::Rc;
use std::sync::Arc;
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
            OutputButton();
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
    let remote = remote_line();
    let lost = remote.as_ref().is_some_and(|(_, lost)| *lost);
    if let Some((line, lost)) = remote {
        Text(
            line,
            style = typography.body_medium.clone(),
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
    // (lost: dimmed until the device is heard again; still steering it, and this device can still be chosen)
    let (tag, alpha) = if lost { ("controls_dimmed", DIMMED) } else { ("controls", 1.0) };
    Column(modifier = Modifier.fill_max_width().test_tag(tag).alpha(alpha), content = || {
        if crate::settings::get().spectrum_bar {
            crate::ui::spectrum_bar::SpectrumBar(Modifier.fill_max_width().padding_sides(top = 8.dp()));
        } else {
            SeekBar(Modifier.fill_max_width().padding_sides(top = 16.dp()));
        }
        Controls();
    });
}

/// The controls' alpha while the device the music plays on is lost.
const DIMMED: f32 = 0.38;

/// While the music is (or is going) on another device's Tını, the line saying so: that it was lost (then true),
/// that its user is being asked, or where it plays: only once the device took it ([`controller::steering`]). None
/// while the `play` awaits its answer, and while the music is being taken back.
#[kompozable]
pub fn remote_line() -> Option<(String, bool)> {
    let Output::Remote { device, lost, pending, .. } = controller::output() else { return None };
    let steering = controller::steering();
    let line = if lost {
        string_resource(Res::string::connection_lost())
    } else if pending {
        string_resource_formatted(Res::string::waiting_approval(), &[&device_name(&device)])
    } else if steering {
        string_resource_formatted(Res::string::playing_on(), &[&device_name(&device)])
    } else {
        return None;
    };
    Some((line, lost))
}

/// Where the music can play, as the menu lists it: this device (None) first, then the devices, as (id, name); the
/// one it plays on kept even while its choice isn't known again.
fn outputs(choices: Vec<(String, String)>, output: &Output) -> Vec<Option<(String, String)>> {
    let mut list: Vec<Option<(String, String)>> = vec![None];
    list.extend(choices.into_iter().map(Some));
    if let Output::Remote { device, .. } = output
        && !list.iter().flatten().any(|(id, _)| id == device)
    {
        list.push(Some((device.clone(), device_name(device))));
    }
    list
}

/// Device `id`'s platform's icon (Konrul's: a phone or a computer).
fn device_icon(id: &str) -> ImageVector {
    use crate::konrul::{KonrulState, konrul_state};
    let android = match konrul_state() {
        KonrulState::Ready(list) => list.iter().any(|d| d.id == id && d.platform == "android"),
        _ => false,
    };
    if android { icons::mobile() } else { icons::desktop() }
}

/// The output button and its menu: only while there is somewhere else to play (another device's track, that device
/// having Tını, the relay on) or the music plays elsewhere.
#[kompozable]
fn OutputButton() {
    let output = controller::output();
    let choices = controller::choices();
    if choices.is_empty() && output == Output::Here {
        return;
    }
    let open = remember(|| mutable_state_of(false));
    let name = string_resource(Res::string::output());
    let list = outputs(choices, &output);
    let current = match &output {
        Output::Here => None,
        Output::Remote { device, .. } => Some(device.clone()),
    };
    let steering = controller::steering();
    Box(content = move || {
        let (opener, name) = (open.clone(), name.clone());
        Tip(name.clone(), move || {
            let (opener, name) = (opener.clone(), name.clone());
            IconButton(
                on_click = move || opener.set(true),
                content = move || VectorIcon(icons::speaker(), Some(name.clone())),
            );
        });
        let shut = open.clone();
        let (list, current, open) = (list.clone(), current.clone(), open.clone());
        DropdownMenu(
            container_color = Color::Transparent, shadow_elevation = 0.dp(), tonal_elevation = 0.dp(), modifier = overlay_glass(Modifier, menu_shape()), shape = Arc::new(menu_shape()),
            expanded = open.get(), on_dismiss_request = move || shut.set(false), content = move || {
            for choice in list.clone() {
                let id = choice.as_ref().map(|(id, _)| id.clone());
                let chosen = id == current;
                let (label, icon, tag) = match &choice {
                    None => (string_resource(Res::string::output_this_device()), device_icon_here(), "output_here".to_string()),
                    Some((id, name)) => (name.clone(), device_icon(id), format!("output_{id}")),
                };
                let close = open.clone();
                let check: Option<Rc<dyn Fn()>> = chosen.then(|| {
                    Rc::new(|| VectorIcon(icons::check(), None, tint = MaterialTheme::color_scheme().primary)) as Rc<dyn Fn()>
                });
                DropdownMenuItem(
                    text = move || Text(label.clone()),
                    leading_icon = Some(Rc::new(move || VectorIcon(icon.clone(), None)) as Rc<dyn Fn()>),
                    trailing_icon = check,
                    modifier = Modifier.test_tag(tag.clone()).semantics(move |s| s.set_selected(chosen)),
                    on_click = move || {
                        close.set(false);
                        if !chosen {
                            controller::choose(id.clone());
                            drain_notices();
                        }
                    },
                );
            }
            if steering {
                RemoteVolume();
            }
        });
    });
}

/// The volume of the Tını the music plays on, under the menu's devices while it plays there: as its last state says,
/// following a drag, and sent as the slider is let go (one control, not one for each step of a drag).
#[kompozable]
fn RemoteVolume() {
    let volume = controller::volume();
    let name = string_resource(Res::string::volume());
    let colors = MaterialTheme::color_scheme();
    let muted = colors.on_surface_variant;
    // (where the finger has the thumb, while dragging)
    let drag = remember(|| mutable_state_of(None::<f32>));
    let value = drag.get().unwrap_or(volume);
    Row(
        modifier = Modifier.width(260.dp()).padding_sides(start = 12.dp(), end = 16.dp(), top = 4.dp(), bottom = 8.dp()),
        vertical_alignment = Alignment::CenterVertically,
        content = move || {
            VectorIcon(icons::speaker(), None, tint = muted);
            Spacer(modifier = Modifier.width(12.dp()));
            let state = remember(|| SliderState::new(value, 0, 0.0..=1.0));
            state.set_value(value);
            let (moving, letting_go, name) = (drag.clone(), drag.clone(), name.clone());
            StateSlider(
                state = state,
                on_value_change = move |v: f32| moving.set(Some(v)),
                modifier = Modifier.weight(1.0).test_tag("remote_volume").semantics(move |s| s.set_content_description(name.clone())),
                on_value_change_finished = Some(Rc::new(move || {
                    if let Some(v) = letting_go.peek() {
                        steer(|| controller::set_volume(v));
                    }
                    letting_go.set(None);
                }) as Rc<dyn Fn()>),
                thumb = Some(crate::ui::seek_bar::thin_thumb(colors)),
                track = Some(crate::ui::seek_bar::thin_track(colors)),
            );
        },
    );
}

/// This device's icon: a phone on Android, a computer on the desktop.
fn device_icon_here() -> ImageVector {
    if cfg!(target_os = "android") { icons::mobile() } else { icons::desktop() }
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
