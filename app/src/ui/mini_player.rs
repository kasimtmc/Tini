//! The mini player: over the tabs while something is queued, the current track's cover, title and artist, a
//! play/pause button and a thin line of how far it is. A tap opens Now playing. Frosted glass, as the tabs' pill.
//! While the music is on another device's Tını, the line under the title says so (where it plays, that it waits for
//! approval, or that it was lost) in place of the artist.

use crate::Res;
use crate::remote::controller;
use crate::ui::glass::glass;
use crate::ui::icons;
use crate::ui::tip::Tip;
use crate::ui::lists::{Cover, ROW_COVER_PX};
use crate::ui::seek_bar::ProgressLine;
use crate::ui::shell::{Screen, drain_notices, push};
use kompoz::prelude::*;

/// Its height, for what it must leave room for.
pub const MINI_PLAYER_HEIGHT_DP: f32 = 66.0;

/// The track's artist, or the strings' unknown one.
#[kompozable]
pub fn artist_or_unknown(artist: &Option<String>) -> String {
    match artist.as_deref().filter(|a| !a.is_empty()) {
        Some(a) => a.to_string(),
        None => string_resource(Res::string::unknown_artist()),
    }
}

/// What play or pause says, as the player is now (its icon's description and its tooltip).
#[kompozable]
pub fn play_pause_name(playing: bool) -> String {
    string_resource(if playing { Res::string::pause() } else { Res::string::play() })
}

/// Play or pause, as the player is now: its icon, described as `name` ([`play_pause_name`]).
#[kompozable]
pub fn PlayPauseIcon(playing: bool, size: Dp, name: String) {
    let icon = if playing { icons::pause() } else { icons::play() };
    VectorIcon(icon, Some(name), modifier = Modifier.size(size));
}

#[kompozable]
pub fn MiniPlayer(modifier: Modifier) {
    // (the music on another device's Tını: what it plays)
    let Some(t) = controller::current() else { return };
    let playing = controller::is_playing();
    let shape = RoundedCornerShape(20.dp());
    Column(
        modifier = modifier
            .test_tag("mini_player")
            .then(glass(Modifier, shape, 0.72))
            .clickable(on_click = || push(Screen::NowPlaying)),
        content = move || {
            let t = t.clone();
            Row(
                modifier = Modifier.fill_max_width().height((MINI_PLAYER_HEIGHT_DP - 2.0).dp()).padding_sides(start = 8.dp(), end = 4.dp()),
                vertical_alignment = Alignment::CenterVertically,
                horizontal_arrangement = Arrangement::spaced_by(12.dp()),
                content = move || {
                    Cover(t.album_id, t.uri.clone(), ROW_COVER_PX, Modifier.size(48.dp()), 10.dp());
                    let (title, artist) = (t.title.clone(), artist_or_unknown(&t.artist));
                    let remote = crate::ui::now_playing::remote_line();
                    Column(modifier = Modifier.weight(1.0), content = move || {
                        Text(title.clone(), max_lines = 1, overflow = TextOverflow::Ellipsis, style = MaterialTheme::typography().title_small);
                        let colors = MaterialTheme::color_scheme();
                        let (line, color, tag) = match remote.clone() {
                            Some((line, lost)) => (line, if lost { colors.error } else { colors.primary }, "mini_remote_line"),
                            None => (artist.clone(), colors.on_surface_variant, "mini_artist"),
                        };
                        Text(
                            line,
                            max_lines = 1,
                            overflow = TextOverflow::Ellipsis,
                            style = MaterialTheme::typography().body_small,
                            color = color,
                            modifier = Modifier.test_tag(tag),
                        );
                    });
                    let name = play_pause_name(playing);
                    Tip(name.clone(), move || {
                        let name = name.clone();
                        IconButton(
                            on_click = || {
                                controller::toggle();
                                drain_notices();
                            },
                            content = move || PlayPauseIcon(playing, 28.dp(), name.clone()),
                        );
                    });
                },
            );
            ProgressLine(Modifier.fill_max_width().height(2.dp()));
        },
    );
}
