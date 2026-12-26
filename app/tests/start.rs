//! The start's order: nothing is read before the platform is there; once the permission is there the library is
//! read, and only then is the saved queue restored (paused, at its position). Its own process: one UI thread.

use kompoz::named_args;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use tini::platform::{Bridge, Permission, install_bridge};
use tini::player::{Backend, BackendState, Player, install_player, player};
use tini_library::{Queue, Track};

struct Fake {
    ready: AtomicBool,
    dir: PathBuf,
    reads: Mutex<usize>,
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

impl Bridge for Fake {
    fn query_audio(&self) -> Vec<Track> {
        *self.reads.lock().unwrap() += 1;
        vec![flac(1), flac(2), flac(3)]
    }
    fn permission(&self) -> Permission {
        if self.is_ready() { Permission::Granted } else { Permission::None }
    }
    fn request_permission(&self) {}
    fn open_app_settings(&self) {}
    fn cover(&self, _: i64, _: &str, _: u32, _: &Path) -> bool {
        false
    }
    fn cache_dir(&self) -> PathBuf {
        self.dir.join("cache")
    }
    fn data_dir(&self) -> PathBuf {
        self.dir.join("data")
    }
    fn is_ready(&self) -> bool {
        self.ready.load(Ordering::SeqCst)
    }
}

#[derive(Default)]
struct Opens {
    uris: Vec<String>,
    paused: bool,
}

#[derive(Clone, Default)]
struct Backing(Rc<RefCell<Opens>>);

impl Backend for Backing {
    fn open(&self, uri: &str) {
        let mut o = self.0.borrow_mut();
        o.uris.push(uri.to_string());
        o.paused = false;
    }
    fn play(&self) {
        self.0.borrow_mut().paused = false;
    }
    fn pause(&self) {
        self.0.borrow_mut().paused = true;
    }
    fn seek(&self, _: u64) {}
    fn state(&self) -> BackendState {
        if self.0.borrow().paused { BackendState::Paused } else { BackendState::Playing }
    }
    fn position_ms(&self) -> u64 {
        0
    }
    fn duration_ms(&self) -> u64 {
        180_000
    }
}

#[test]
fn the_queue_is_restored_after_the_first_read() {
    let dir = std::env::temp_dir().join(format!("tini-start-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let fake: &'static Fake =
        Box::leak(Box::new(Fake { ready: AtomicBool::new(false), dir: dir.clone(), reads: Mutex::new(0) }));
    install_bridge(fake);
    // The last run's queue: tracks 1, 2, 3, the second playing 42 s in.
    let mut q = Queue::new();
    q.replace(vec![1, 2, 3], 1);
    std::fs::create_dir_all(fake.data_dir()).unwrap();
    std::fs::write(fake.data_dir().join("queue.txt"), q.to_text(42_000)).unwrap();
    let backing = Backing::default();
    install_player(Player::with_backend(Box::new(backing.clone()), fake.data_dir(), fake.cache_dir()));

    // Before the platform is there: nothing read, the queue not touched.
    let rule = kompoz::test::KompozTestRule::new(tini::App);
    rule.advance_time_by(1_000);
    assert_eq!(*fake.reads.lock().unwrap(), 0);
    assert!(!player().has_queue());
    assert!(!tini::library::status().checked);

    // The platform comes (Android's nativeInit): the library is read, then the queue restored, paused.
    fake.ready.store(true, Ordering::SeqCst);
    tini::platform::library_changed();
    named_args!(rule.wait_until(timeout_millis = 5_000, condition = || tini::library::library().tracks.len() == 3));
    rule.wait_for_idle();
    assert_eq!(player().queue_ids(), [1, 2, 3]);
    assert_eq!(player().current().map(|t| t.id), Some(2));
    assert_eq!(backing.0.borrow().uris, ["content://media/external/audio/media/2"]);
    assert!(backing.0.borrow().paused);

    // A later change reads again; the queue stays, nothing is opened again.
    tini::platform::library_changed();
    rule.advance_time_by(600);
    named_args!(rule.wait_until(timeout_millis = 5_000, condition = || *fake.reads.lock().unwrap() == 2));
    rule.wait_for_idle();
    assert_eq!(player().queue_ids(), [1, 2, 3]);
    assert_eq!(backing.0.borrow().uris.len(), 1);
}
