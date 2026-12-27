//! Tını without its screen: the work Root's effects do — the receiver's commands applied to the player, its states
//! sent to the controller, the player moved on at a track's end, the library read once — done when no composition
//! does it: Android's Tını started by Konrul's broadcast with no activity, or its screen locked while it plays for
//! another device, or behind another app. The screen beats each second while it draws ([`UiBeat`], in the root); while it beats,
//! this does nothing ([`step`]).
//!
//! On Android a thread wakes the main thread four times a second while there is work ([`pump_wanted`]: a controller
//! attached, a `play` waiting for the library, commands not applied yet, the library being read), and 5 s more; then it
//! sleeps until [`ensure_running`] wakes it (Konrul's message, a controller attaching, a held `play`). The work runs there, under a KompozR dispatcher of its own (KompozR's player and its states
//! want one on the main thread, and a process with no activity has none). The process hook registers the foreground
//! service's Rust side ([`process_start`]). The desktop's window always composes: there this is never started.

use crate::player::Player;
use crate::remote::receiver;
use kompoz::prelude::*;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tini_konrul::Message;

/// The screen counts as there while its last beat is this recent.
const ALIVE: Duration = Duration::from_millis(2_500);
/// How often the screen beats.
const BEAT_MS: u64 = 1_000;

fn origin() -> Instant {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    *ORIGIN.get_or_init(Instant::now)
}

/// When the screen beat last, in ms since [`origin`], plus one (0: never).
static BEAT: AtomicU64 = AtomicU64::new(0);

fn since_origin_ms() -> u64 {
    origin().elapsed().as_millis().min(u64::MAX as u128 - 1) as u64 + 1
}

/// The screen's coroutines ran now.
pub fn beat() {
    BEAT.store(since_origin_ms(), Ordering::Relaxed);
}

/// Forgets the screen's beats (a test's: the screen gone).
#[doc(hidden)]
pub fn forget_beat() {
    BEAT.store(0, Ordering::Relaxed);
}

/// Whether the screen's coroutines ran within the last 2.5 s.
pub fn screen_alive() -> bool {
    let last = BEAT.load(Ordering::Relaxed);
    last != 0 && since_origin_ms().saturating_sub(last) < ALIVE.as_millis() as u64
}

/// Beats each second while the screen draws frames. In the root, always composed. A frame, not only a coroutine:
/// Android's screen in the background (the app behind another, not closed) keeps running its coroutines but draws and
/// composes nothing, so the receiver's commands the composition would apply wait; with no frame the beat stops and
/// the work is done here instead.
#[kompozable]
pub fn UiBeat() {
    LaunchedEffect((), async {
        loop {
            with_frame_nanos(|_| beat()).await;
            delay_ms(BEAT_MS).await;
        }
    });
}

/// One round of the screen's work on `p` at `now`, unless the screen does it ([`screen_alive`]): the player moved
/// on (a track's end, a failure), what the controller asked of it done, and the state due; the messages to send
/// (blocking: from a worker, [`receiver::send_all`]). On the player's thread.
pub fn step(p: &Player, now: Instant) -> Vec<(String, Message)> {
    if screen_alive() {
        return Vec::new();
    }
    if p.has_queue() {
        p.tick();
    }
    crate::open_remote::apply(p);
    resolve_stream(p);
    crate::open_remote::follow(p);
    let mut out = receiver::apply(p);
    out.extend(receiver::tick(p, now));
    out
}

/// The stream the player asks for, got from Konrul with no screen ([`crate::player::StreamResolver`]'s work): asked
/// on a thread of its own once per request (a patient one again each second for a while), the answer handed to the
/// player at a later round. Another device's track played for a controller while the screen is away needs it.
fn resolve_stream(p: &Player) {
    use std::sync::Mutex;
    static ASKED: AtomicU64 = AtomicU64::new(0);
    static ANSWERS: Mutex<Vec<(u64, Result<String, String>)>> = Mutex::new(Vec::new());
    let answers: Vec<_> = ANSWERS.lock().unwrap_or_else(|e| e.into_inner()).drain(..).collect();
    for (generation, result) in answers {
        p.stream_ready(generation, result);
    }
    let Some(r) = p.pending_stream() else { return };
    if ASKED.swap(r.generation, Ordering::Relaxed) == r.generation {
        return;
    }
    let spawned = std::thread::Builder::new().name("tini-stream".into()).spawn(move || {
        let mut left = if r.patient { crate::player::PATIENT_ASKS } else { 1 };
        let result = loop {
            let result = crate::remote::stream_url(&r.device, &r.path);
            left -= 1;
            if result.is_ok() || left == 0 {
                break result;
            }
            std::thread::sleep(Duration::from_secs(1));
        };
        ANSWERS.lock().unwrap_or_else(|e| e.into_inner()).push((r.generation, result));
    });
    if spawned.is_err() {
        crate::platform::bridge().log("headless: no thread for a stream");
    }
}

/// The library being read for the work with no screen (Android's).
static READING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the work with no screen has anything to do now or soon: the receiver busy ([`receiver::busy`]), Raf's songs
/// to play ([`crate::open_remote::busy`]) or the
/// library being read for it.
pub fn pump_wanted() -> bool {
    receiver::busy() || crate::open_remote::busy() || READING.load(Ordering::Relaxed)
}

#[cfg(target_os = "android")]
pub use android::{ensure_running, process_start};

/// The screen's work done without it from now on, whenever it isn't there: nothing here (the desktop's window always
/// composes).
#[cfg(not(target_os = "android"))]
pub fn ensure_running() {}

#[cfg(target_os = "android")]
mod android {
    use crate::platform::bridge;
    use kompoz::coroutines::Dispatcher;
    use kompoz::platform::android::runtime::{self, BackgroundService, ServiceCommand, ServiceHandle, StartMode};
    use std::cell::RefCell;
    use std::sync::{Condvar, Mutex, Once};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    /// How often the main thread is woken for the work.
    const PUMP: Duration = Duration::from_millis(250);
    /// Rounds with nothing wanted before the thread sleeps (5 s: the last state's send, a stop's last round).
    const IDLE_ROUNDS: u32 = 20;

    /// Set to wake the sleeping thread.
    static WAKE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

    /// The app's process starting (KompozR's runtime, on the main thread; with an activity or without): the
    /// foreground service's Rust side registered.
    pub fn process_start() {
        runtime::register_service("com.plyg.tini.PlaybackService", || Box::new(Playback));
    }

    /// PlaybackService's Rust side: its Kotlin puts it in the foreground; here the work is made sure to run.
    struct Playback;

    impl BackgroundService for Playback {
        fn on_start_command(&mut self, _: &ServiceHandle, _: ServiceCommand) -> StartMode {
            ensure_running();
            StartMode::NotSticky
        }
    }

    /// The screen's work done on the main thread whenever the screen isn't there, while there is work: the thread
    /// started (once a process), and woken if it sleeps.
    pub fn ensure_running() {
        static STARTED: Once = Once::new();
        STARTED.call_once(|| {
            let spawned = std::thread::Builder::new().name("tini-headless".into()).spawn(|| {
                loop {
                    let mut idle = 0;
                    while idle < IDLE_ROUNDS {
                        std::thread::sleep(PUMP);
                        runtime::run_on_main_thread(pump);
                        idle = if super::pump_wanted() { 0 } else { idle + 1 };
                    }
                    // (nothing to do: asleep until woken)
                    let (lock, woken) = &WAKE;
                    let mut flag = lock.lock().unwrap_or_else(|e| e.into_inner());
                    while !*flag {
                        flag = woken.wait(flag).unwrap_or_else(|e| e.into_inner());
                    }
                    *flag = false;
                }
            });
            if spawned.is_err() {
                bridge().log("headless: no thread");
            }
        });
        let (lock, woken) = &WAKE;
        *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
        woken.notify_one();
    }

    thread_local! {
        /// The work's own dispatcher (the main thread's).
        static DISPATCHER: RefCell<Option<Dispatcher>> = const { RefCell::new(None) };
    }

    fn dispatcher() -> Dispatcher {
        DISPATCHER.with(|cell| {
            cell.borrow_mut()
                .get_or_insert_with(|| {
                    let d = Dispatcher::new();
                    // (a coroutine woken runs at once, not at the next round)
                    d.set_notify(|| runtime::run_on_main_thread(run_ready));
                    d
                })
                .clone()
        })
    }

    fn run_ready() {
        dispatcher().run_ready();
    }

    /// One round on the main thread: the dispatcher's coroutines (KompozR's player's, when it was made here) run, and
    /// unless the screen is there, its work done.
    fn pump() {
        let d = dispatcher();
        // (no screen's dispatcher: this one is the main thread's, as the player is made under it)
        if Dispatcher::try_main().is_none() {
            d.make_main();
        }
        d.run(super::origin().elapsed().as_nanos().min(i64::MAX as u128) as i64);
        if super::screen_alive() {
            return;
        }
        read_library_once();
        let out = super::step(crate::player::player(), Instant::now());
        if !out.is_empty() {
            let sent = std::thread::Builder::new().name("tini-send".into()).spawn(move || crate::remote::receiver::send_all(out));
            if sent.is_err() {
                bridge().log("headless: no thread to send");
            }
        }
    }

    /// The library read once on a worker when nothing read it yet (no screen's loader), made the app's on the main
    /// thread.
    fn read_library_once() {
        static ASKED: AtomicBool = AtomicBool::new(false);
        if crate::library::status().checked || !bridge().is_ready() || ASKED.swap(true, Ordering::Relaxed) {
            return;
        }
        crate::settings::bridge_ready();
        super::READING.store(true, Ordering::Relaxed);
        let spawned = std::thread::Builder::new().name("tini-read".into()).spawn(|| {
            let result = crate::library::read_platform();
            runtime::run_on_main_thread(move || {
                crate::library::take(result);
                super::READING.store(false, Ordering::Relaxed);
            });
        });
        if spawned.is_err() {
            super::READING.store(false, Ordering::Relaxed);
            bridge().log("headless: no thread to read the library");
        }
    }
}
