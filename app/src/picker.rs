//! The system's photo picker, shared by its owners: a playlist's picture and a track's cover. The one asking says
//! what for before the picker shows; the platform's answer comes to [`picked`], which hands it to that owner.

use std::sync::{Mutex, OnceLock};

pub use crate::playlists::Picked;

/// What the picker is up for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickFor {
    /// The picture of the list of this id.
    PlaylistCover(String),
    /// The cover of the tags editor open now.
    TrackCover,
}

fn slot() -> &'static Mutex<Option<PickFor>> {
    static SLOT: OnceLock<Mutex<Option<PickFor>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

fn lock() -> std::sync::MutexGuard<'static, Option<PickFor>> {
    slot().lock().unwrap_or_else(|e| e.into_inner())
}

/// The picker is shown for `what` (in place of an earlier ask never answered).
pub fn set(what: PickFor) {
    *lock() = Some(what);
}

/// What the picker was up for, taken if `want` says it is the caller's (else left for its owner).
pub fn take(want: impl Fn(&PickFor) -> bool) -> Option<PickFor> {
    let mut s = lock();
    if s.as_ref().is_some_and(want) { s.take() } else { None }
}

/// The longest side, in pixels, the platform scales the picked picture to for what the picker is up for: a
/// track's cover 1000, a playlist's picture 1024.
pub fn side() -> u32 {
    match *lock() {
        Some(PickFor::TrackCover) => 1000,
        _ => 1024,
    }
}

/// What the picker is up for now (none: nothing asked, or its owner took it back).
pub fn current() -> Option<PickFor> {
    lock().clone()
}

/// The platform's answer, handed to the owner the picker was shown for (none: nothing asked, it is dropped). From
/// Android's main thread, or the desktop's picker thread (what it touches is shared safely: the slot behind its
/// lock, the owners' states): the slot is read here and taken by its owner.
pub fn picked(answer: Picked) {
    let what = lock().clone();
    match what {
        Some(PickFor::PlaylistCover(_)) => crate::playlists::picked(answer),
        Some(PickFor::TrackCover) => crate::tags::picked(answer),
        None => {}
    }
}

/// The answer of a picker shown for `owner`: handed on only if the picker is still up for it (an owner that took it
/// back, or another that asked since, gets nothing of it).
pub fn picked_for(owner: Option<PickFor>, answer: Picked) {
    if owner.is_some() && current() == owner {
        picked(answer);
    }
}
