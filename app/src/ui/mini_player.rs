//! The mini player: over the tabs while something is queued, the current track's cover, title and artist, a
//! play/pause button and a thin line of how far it is. A tap opens Now playing. Frosted glass, as the tabs' pill.

use crate::Res;
use crate::player::player;
use crate::ui::lists::{Cover, ROW_COVER_PX};
use crate::ui::seek_bar::ProgressLine;
use crate::ui::shell::{Screen, drain_notices, push};
use kompoz::prelude::*;
use kompoz::ui::draw::{BlurType, BlurredEdgeTreatment};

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

/// Play or pause, as the player is now: its icon and what it says.
#[kompozable]
pub fn PlayPauseIcon(playing: bool, size: Dp) {
    let (icon, label) = if playing {
        (Icons::Filled::Pause(), Res::string::pause())
    } else {
        (Icons::Filled::PlayArrow(), Res::string::play())
    };
    VectorIcon(icon, Some(string_resource(label)), modifier = Modifier.size(size));
}

#[kompozable]
pub fn MiniPlayer(modifier: Modifier) {
    let p = player();
    let Some(t) = p.current() else { return };
    let playing = p.is_playing();
    let colors = MaterialTheme::color_scheme();
    let shape = RoundedCornerShape(20.dp());
    Column(
        modifier = modifier
            .test_tag("mini_player")
            .blur(24.dp(), edge_treatment = BlurredEdgeTreatment(shape.clone()), blur_type = BlurType::Morph)
            .clip(shape)
            .background(colors.surface_container_highest.copy(alpha = 0.72))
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
                    Column(modifier = Modifier.weight(1.0), content = move || {
                        Text(title.clone(), max_lines = 1, overflow = TextOverflow::Ellipsis, style = MaterialTheme::typography().title_small);
                        Text(
                            artist.clone(),
                            max_lines = 1,
                            overflow = TextOverflow::Ellipsis,
                            style = MaterialTheme::typography().body_small,
                            color = MaterialTheme::color_scheme().on_surface_variant,
                        );
                    });
                    IconButton(
                        on_click = || {
                            player().toggle();
                            drain_notices();
                        },
                        content = move || PlayPauseIcon(playing, 28.dp()),
                    );
                },
            );
            ProgressLine(Modifier.fill_max_width().height(2.dp()));
        },
    );
}
