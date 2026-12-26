//! The app's composition drives the player: ticked every 500 ms while it plays, without any state or queue change.
//! Its own process: one UI thread (the test's), where the installed player lives.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use tini::platform::{Bridge, Permission, install_bridge};
use tini::player::{Backend, BackendState, Notice, Player, install_player, player};
use tini_library::{Library, Track};

/// A platform that never gives the library (no permission): the app's loader leaves the test's library and queue
/// alone.
struct NoLibrary;

impl Bridge for NoLibrary {
    fn query_audio(&self) -> Vec<Track> {
        Vec::new()
    }
    fn permission(&self) -> Permission {
        Permission::None
    }
    fn request_permission(&self) {}
    fn open_app_settings(&self) {}
    fn cover(&self, _: i64, _: &str, _: u32, _: &Path) -> bool {
        false
    }
    fn cache_dir(&self) -> PathBuf {
        std::env::temp_dir()
    }
    fn data_dir(&self) -> PathBuf {
        std::env::temp_dir()
    }
}

#[derive(Default)]
struct FakeState {
    opens: Vec<String>,
    state: BackendState,
    position: u64,
    failing: Vec<String>,
}

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<FakeState>>);

impl Fake {
    fn set(&self, state: BackendState, position: u64) {
        let mut s = self.0.borrow_mut();
        s.state = state;
        s.position = position;
    }
}

impl Backend for Fake {
    fn open(&self, uri: &str) {
        let mut s = self.0.borrow_mut();
        s.opens.push(uri.to_string());
        s.position = 0;
        s.state = if s.failing.iter().any(|f| f == uri) {
            BackendState::Failed("cannot open".into())
        } else {
            BackendState::Playing
        };
    }
    fn play(&self) {}
    fn pause(&self) {}
    fn seek(&self, ms: u64) {
        self.0.borrow_mut().position = ms;
    }
    fn state(&self) -> BackendState {
        self.0.borrow().state.clone()
    }
    fn position_ms(&self) -> u64 {
        self.0.borrow().position
    }
    fn duration_ms(&self) -> u64 {
        180_000
    }
}

fn flac(id: i64) -> Track {
    Track {
        id,
        uri: format!("content://media/external/audio/media/{id}"),
        name: format!("{id}.flac"),
        mime: "audio/flac".into(),
        title: format!("Track {id}"),
        duration_ms: 180_000,
        ..Track::default()
    }
}

#[test]
fn the_ticker_ticks_while_playing() {
    install_bridge(&NoLibrary);
    let root = std::env::temp_dir().join(format!("tini-ticker-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let fake = Fake::default();
    fake.0.borrow_mut().failing.push(flac(1).uri);
    let p = Player::with_backend(Box::new(fake.clone()), root.join("data"), root.join("cache"));
    p.library_reloaded(Arc::new(Library::new(vec![flac(1), flac(2), flac(3)])));
    // Track 1 fails: a run of failures starts (one notice), track 2 plays.
    p.play_list(vec![1, 2, 3], 0);
    p.tick();
    assert!(matches!(p.take_notice(), Some(Notice::SkippedUnplayable { .. })));
    install_player(p);

    let rule = kompoz::test::KompozTestRule::new(tini::App);
    rule.wait_for_idle();
    // Track 2 gets past 2 s: no state, no queue change, only a periodic tick sees it (the run ends).
    fake.set(BackendState::Playing, 2_500);
    rule.advance_time_by(1_200);
    // Then it fails: a new run, so a new notice; track 3 plays.
    fake.set(BackendState::Failed("decode".into()), 2_600);
    rule.advance_time_by(1_200);
    assert_eq!(player().take_notice(), Some(Notice::SkippedUnplayable { title: "Track 2".into() }));
    assert_eq!(fake.0.borrow().opens.len(), 3);
}
