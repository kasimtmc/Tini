//! Whether another device may control this Tını: asked once per device, the answer kept in the settings
//! (`allowed=` / `refused=` lines) and changed there (a device taken out of the list is asked again).
//!
//! A device neither allowed nor refused makes a *question* ([`decide`] answers [`Decision::Pending`]): the app's
//! dialog shows it ([`questions`], `ui::remote_question`), and when Tını isn't in front ([`set_in_front`]: Android's
//! activity resumed, the desktop's window focused) the platform asks it by a notification too ([`Bridge::ask`]). The
//! dialog stays until it is answered, so a notification Android didn't let Tını show is answered as Tını comes to
//! the front. The answer ([`answered`], from the dialog or the notification, on any thread) is kept, and the device's
//! `play` held meanwhile is handled again when it came within 60 s; a later answer is only kept (the controller has
//! given up by then). One question per device at a time.
//!
//! An answer names its question and the question's device ([`answered`]): it counts only when that question is still
//! asked and is that device's. Question ids are new in each run (seeded from the clock and the process), so a
//! notification left from an earlier run (Android keeps them; its leftovers are taken away as Tını starts) can't
//! answer a question of this one, and an answer can't let in a device it didn't name.
//!
//! [`decide`] runs on the relay's thread: the question's words are read there, in the app's language. The logs never
//! say a device's name or id.
//!
//! [`Bridge::ask`]: crate::platform::Bridge::ask

use crate::Res;
use crate::platform::bridge;
use crate::settings;
use kompoz::prelude::*;
use kompoz::resources::{
    LanguageQualifier, RegionQualifier, ResourceEnvironment, StringResource, get_string_formatted_in, get_string_in,
    get_system_resource_environment, run_blocking,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// How long a controller waits for the answer: one given later is only kept.
pub const WAIT: Duration = Duration::from_secs(60);

/// What this Tını says to a device that wants to control it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Allowed,
    Refused,
    /// Being asked: the answer comes later.
    Pending,
}

/// A device being asked about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// The question's own number (the notification's).
    pub id: u64,
    /// The Konrul device id.
    pub device: String,
    /// The device's name as Konrul gives it (its id while it is unknown).
    pub name: String,
}

#[derive(Default)]
struct Asking {
    /// The last id given; 0: none yet in this run (seeded at the first question).
    next: u64,
    /// The questions not answered yet, the oldest first, with when each was asked.
    questions: Vec<(Question, Instant)>,
}

fn asking() -> MutexGuard<'static, Asking> {
    static ASKING: Mutex<Asking> = Mutex::new(Asking { next: 0, questions: Vec::new() });
    ASKING.lock().unwrap_or_else(|e| e.into_inner())
}

/// The questions not answered yet (a state: the dialog follows it).
fn shown() -> &'static MutableState<Vec<Question>> {
    static STATE: OnceLock<MutableState<Vec<Question>>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(Vec::new()))
}

fn publish(a: &Asking) {
    shown().set(a.questions.iter().map(|(q, _)| q.clone()).collect());
}

/// Whether Tini is in front (none told yet: not, so a notification asks too).
static IN_FRONT: AtomicBool = AtomicBool::new(false);

/// The platform tells whether Tını is in front now (the user sees it): a question is asked by the dialog alone then,
/// else by a notification too.
pub fn set_in_front(front: bool) {
    IN_FRONT.store(front, Ordering::Relaxed);
}

/// The questions not answered yet, the oldest first. Read in a composition, that composition runs again when they
/// change.
pub fn questions() -> Vec<Question> {
    shown().get()
}

/// The devices allowed to control this Tını.
pub fn allowed() -> Vec<String> {
    settings::get().allowed
}

/// The devices refused.
pub fn refused() -> Vec<String> {
    settings::get().refused
}

/// Whether `device` (a Konrul device id) may control this Tını: allowed or refused as kept, else asked (a question,
/// once while it waits) and pending. On the relay's thread (it may ask Konrul for the device's name, blocking).
pub fn decide(device: &str) -> Decision {
    let known = kept(device);
    if known == Decision::Pending {
        ask(device);
    }
    known
}

/// Whether `device` was allowed or refused already; pending when it wasn't (nothing asked). Never blocks.
pub fn kept(device: &str) -> Decision {
    let s = settings::get();
    if s.allowed.iter().any(|d| d == device) {
        Decision::Allowed
    } else if s.refused.iter().any(|d| d == device) {
        Decision::Refused
    } else {
        Decision::Pending
    }
}

/// Asks about `device`, unless it is being asked already (in its 60 s; an older question of it is put again). It may
/// ask Konrul for the device's name (blocking).
pub(crate) fn ask(device: &str) {
    let old = {
        let mut a = asking();
        if a.questions.iter().any(|(q, at)| q.device == device && at.elapsed() < WAIT) {
            return;
        }
        let old: Vec<u64> = a.questions.iter().filter(|(q, _)| q.device == device).map(|(q, _)| q.id).collect();
        a.questions.retain(|(q, _)| q.device != device);
        old
    };
    for id in old {
        bridge().unask(id);
    }
    let name = device_name(device);
    let id = {
        let mut a = asking();
        a.next = if a.next == 0 { seed() } else { (a.next + 1) & ID_MASK };
        let id = a.next.max(1);
        a.next = id;
        a.questions.push((Question { id, device: device.to_string(), name: name.clone() }, Instant::now()));
        publish(&a);
        id
    };
    let front = IN_FRONT.load(Ordering::Relaxed);
    bridge().log(if front { "trust: asked in the app" } else { "trust: asked by a notification" });
    if !front {
        let env = environment();
        let question = run_blocking(get_string_formatted_in(&env, &Res::string::control_question(), &[&name]))
            .unwrap_or_default();
        bridge().ask(id, device, &question, &text(&env, Res::string::allow()), &text(&env, Res::string::refuse()));
    }
}

/// The user's answer to question `id`, asked about `device` (the dialog's, or the notification's: from any thread):
/// kept for the device, the notification taken away, and the device's held `play` handled when the answer came
/// within 60 s. Ignored unless question `id` is still asked and is `device`'s (answered already, from an earlier run,
/// or another device's).
pub fn answered(id: u64, device: &str, allow: bool) {
    let found = {
        let mut a = asking();
        let i = a.questions.iter().position(|(q, _)| q.id == id && q.device == device);
        let found = i.map(|i| a.questions.remove(i));
        if found.is_some() {
            publish(&a);
        }
        found
    };
    let Some((q, at)) = found else { return };
    bridge().unask(id);
    remember(&q.device, allow);
    let in_time = at.elapsed() < WAIT;
    bridge().log(match (allow, in_time) {
        (true, true) => "trust: allowed",
        (false, true) => "trust: refused",
        (_, false) => "trust: answered late",
    });
    super::receiver::answered(&q.device, in_time);
}

/// Keeps `device` as allowed (or refused, which ends a session it runs now), out of the other list.
pub fn remember(device: &str, allow: bool) {
    if !settings::keepable_id(device) {
        return;
    }
    settings::change(|s| {
        s.allowed.retain(|d| d != device);
        s.refused.retain(|d| d != device);
        if allow { s.allowed.push(device.to_string()) } else { s.refused.push(device.to_string()) }
    });
    if !allow {
        super::receiver::dismiss(device);
    }
}

/// Takes `device` out of the lists (the settings' ×): it is asked again next time, and a session it runs now ends
/// ([`super::receiver::dismiss`]).
pub fn forget(device: &str) {
    settings::change(|s| {
        s.allowed.retain(|d| d != device);
        s.refused.retain(|d| d != device);
    });
    super::receiver::dismiss(device);
}

/// No question, no device allowed or refused (a test's fresh start).
#[doc(hidden)]
pub fn reset() {
    let mut a = asking();
    a.questions.clear();
    publish(&a);
    drop(a);
    settings::change(|s| {
        s.allowed.clear();
        s.refused.clear();
    });
}

/// As a new run: no question, the ids seeded anew (a test's restart; the settings stay).
#[doc(hidden)]
pub fn restart() {
    let mut a = asking();
    a.questions.clear();
    a.next = 0;
    publish(&a);
}

/// Question ids fit in 62 bits (Java's `long` takes them, positive).
const ID_MASK: u64 = (1 << 62) - 1;

/// A run's first question id: the clock and the process mixed (splitmix64), so another run's ids are not this one's.
fn seed() -> u64 {
    static RUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let mut z = nanos ^ (u64::from(std::process::id()) << 32) ^ RUNS.fetch_add(1, Ordering::Relaxed).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((z ^ (z >> 31)) & ID_MASK).max(1)
}

/// The questions as if asked `by` earlier (a test's clock).
#[doc(hidden)]
pub fn age(by: Duration) {
    for (_, at) in asking().questions.iter_mut() {
        if let Some(earlier) = at.checked_sub(by) {
            *at = earlier;
        }
    }
}

/// `device`'s name as Konrul gives it: Konrul asked again when it isn't known yet (Tını just started by Konrul);
/// its id when Konrul doesn't say. Blocking.
fn device_name(device: &str) -> String {
    use crate::konrul::{KonrulState, konrul_state, read_devices, set_konrul_state};
    let find = |s: &KonrulState| match s {
        KonrulState::Ready(list) => list.iter().find(|d| d.id == device && !d.name.is_empty()).map(|d| d.name.clone()),
        _ => None,
    };
    if let Some(name) = find(&konrul_state()) {
        return name;
    }
    let fresh = read_devices();
    let name = find(&fresh);
    if matches!(fresh, KonrulState::Ready(_)) {
        set_konrul_state(fresh);
    }
    name.unwrap_or_else(|| device.to_string())
}

/// The resources' environment outside a composition, in the app's language when one is chosen.
fn environment() -> ResourceEnvironment {
    let mut env = get_system_resource_environment();
    if let Some(tag) = settings::get().language.tag() {
        env.language = LanguageQualifier::new(tag);
        env.region = RegionQualifier::new("");
    }
    env
}

fn text(env: &ResourceEnvironment, r: StringResource) -> String {
    run_blocking(get_string_in(env, &r)).unwrap_or_default()
}
