//! The desktop's media keys and the system's player panel (KDE's media applet, `playerctl`): KompozR's media
//! controls (MPRIS on Linux) told what plays — the title, artist, album, duration, the cached cover as a `file://`
//! address — and whether it plays; their commands (play, pause, toggle, next, previous, a position) moved to the
//! player. Tını owns `org.mpris.MediaPlayer2.com.plyg.tini`, shown as "Tını".

use crate::player::player;
use crate::remote::controller;
use kompoz::media_control::{MediaControlEvent, MediaControlService, MediaMetadata, MediaPlaybackState, MediaPlaybackStatus};
use kompoz::prelude::*;
use tini_library::Track;

/// The app's id, of which its MPRIS name is made.
const APP_ID: &str = "com.plyg.tini";

/// How long after the app is first composed the media center is registered, ms.
const ATTACH_AFTER_MS: u64 = 100;

/// The name the panel shows.
const DISPLAY_NAME: &str = "Tını";

/// The bus name Tını owns: `org.mpris.MediaPlayer2.com.plyg.tini`.
pub fn bus_name() -> String {
    format!("org.mpris.MediaPlayer2.{}", MediaControlService::sanitize_mpris_suffix(APP_ID))
}

/// What a command of the media center asks of the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerCommand {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    /// To this position, ms.
    Seek(u64),
    /// By this much from where it stands, ms (negative: back).
    SeekBy(i64),
}

/// The player's command for `event`; none for those Tını doesn't take (the volume, a uri to open, raise, quit).
pub fn media_event(event: &MediaControlEvent) -> Option<PlayerCommand> {
    Some(match event {
        MediaControlEvent::Play => PlayerCommand::Play,
        MediaControlEvent::Pause | MediaControlEvent::Stop => PlayerCommand::Pause,
        MediaControlEvent::Toggle => PlayerCommand::Toggle,
        MediaControlEvent::Next => PlayerCommand::Next,
        MediaControlEvent::Previous => PlayerCommand::Previous,
        MediaControlEvent::SetPosition { position_ms } => PlayerCommand::Seek((*position_ms).max(0) as u64),
        MediaControlEvent::SeekBy { offset_ms } => PlayerCommand::SeekBy(*offset_ms),
        _ => return None,
    })
}

/// Does `c` to the app's player (on the UI thread).
pub fn apply(c: PlayerCommand) {
    // (the music on another device's Tını: the keys steer it)
    use crate::remote::controller as p;
    match c {
        PlayerCommand::Play if !p::is_playing() => p::toggle(),
        PlayerCommand::Pause if p::is_playing() => p::toggle(),
        PlayerCommand::Play | PlayerCommand::Pause => {}
        PlayerCommand::Toggle => p::toggle(),
        PlayerCommand::Next => p::next(),
        PlayerCommand::Previous => p::previous(),
        PlayerCommand::Seek(ms) => p::seek(ms),
        PlayerCommand::SeekBy(by) => {
            let to = (p::position_ms() as i64).saturating_add(by).max(0) as u64;
            p::seek(to.min(p::duration_ms()));
        }
    }
    crate::ui::shell::drain_notices();
}

/// What the media center is told of `t`, its cover the file at `cover` (none: no cover).
pub fn metadata_of(t: &Track, cover: Option<&std::path::Path>) -> MediaMetadata {
    MediaMetadata {
        title: Some(t.title.clone()),
        artist: t.artist.clone(),
        album: t.album.clone(),
        cover_url: cover.and_then(|p| p.to_str()).map(crate::platform::desktop::scan::uri_of),
        duration: (t.duration_ms > 0).then_some(t.duration_ms as i64),
    }
}

/// The media center, kept told while the app is composed: registered as it enters (its commands to the player),
/// unregistered as it leaves; what plays and whether it plays, told as they change. Its own scope: the player's
/// changes recompose only it.
#[kompozable]
pub fn MediaControls() {
    // (registered once the window has shown: a bus slow to give the name (10 s at most) never holds its first frame)
    LaunchedEffect((), async {
        delay_ms(ATTACH_AFTER_MS).await;
        MediaControlService::configure(bus_name(), DISPLAY_NAME.to_string());
        MediaControlService::attach(|event| {
            if let Some(c) = media_event(&event) {
                apply(c);
            }
        });
    });
    DisposableEffect((), || on_dispose(MediaControlService::detach));
    // (while the music plays on another device's Tını: what it plays, as Now Playing shows it)
    let current = controller::current();
    // (the cover cached for Now playing: looked at again when it lands)
    let cover = current.as_ref().and_then(|t| crate::library::cover_path(t.album_id, &t.uri, crate::ui::lists::BIG_COVER_PX));
    let metadata = current.as_ref().map(|t| metadata_of(t, cover.as_deref())).unwrap_or_default();
    LaunchedEffect(metadata.clone(), async move { MediaControlService::set_metadata(&metadata) });
    let status = match (current.is_some(), controller::is_playing()) {
        (false, _) => MediaPlaybackStatus::STOPPED,
        (true, true) => MediaPlaybackStatus::PLAYING,
        (true, false) => MediaPlaybackStatus::PAUSED,
    };
    // (told again on each of the player's changes and the remote's states: a seek, a track; the position goes on by
    // itself while it plays)
    LaunchedEffect((status, player().revision(), controller::revision()), async move {
        let position_ms = Some(controller::position_ms() as i64);
        MediaControlService::set_playback_state(&MediaPlaybackState { status, position_ms });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_map_to_the_player() {
        assert_eq!(media_event(&MediaControlEvent::Toggle), Some(PlayerCommand::Toggle));
        assert_eq!(media_event(&MediaControlEvent::Play), Some(PlayerCommand::Play));
        assert_eq!(media_event(&MediaControlEvent::Pause), Some(PlayerCommand::Pause));
        assert_eq!(media_event(&MediaControlEvent::Next), Some(PlayerCommand::Next));
        assert_eq!(media_event(&MediaControlEvent::Previous), Some(PlayerCommand::Previous));
        assert_eq!(media_event(&MediaControlEvent::SetPosition { position_ms: 1_500 }), Some(PlayerCommand::Seek(1_500)));
        assert_eq!(media_event(&MediaControlEvent::SetPosition { position_ms: -3 }), Some(PlayerCommand::Seek(0)));
        assert_eq!(media_event(&MediaControlEvent::SeekBy { offset_ms: -2_000 }), Some(PlayerCommand::SeekBy(-2_000)));
        assert_eq!(media_event(&MediaControlEvent::SetVolume { volume: 0.5 }), None);
        assert_eq!(media_event(&MediaControlEvent::Quit), None);
    }

    #[test]
    fn the_bus_name_is_tinis() {
        assert_eq!(bus_name(), "org.mpris.MediaPlayer2.com.plyg.tini");
    }

    #[test]
    fn a_cover_is_a_file_address() {
        let t = Track { title: "Şarkı".into(), artist: Some("Ayla".into()), duration_ms: 1_000, ..Track::default() };
        let m = metadata_of(&t, Some(std::path::Path::new("/home/u/.cache/tini/covers/7 a.jpg")));
        assert_eq!(m.title.as_deref(), Some("Şarkı"));
        assert_eq!(m.cover_url.as_deref(), Some("file:///home/u/.cache/tini/covers/7%20a.jpg"));
        assert_eq!(m.duration, Some(1_000));
        assert_eq!(metadata_of(&t, None).cover_url, None);
    }
}
