//! Tını's updates, from its GitHub releases (as Konrul's): the latest release looked for 20 s after the app starts and
//! twice a day while "check automatically" is on, or by hand; a newer one shown on Settings' card, whose button opens
//! its release page.

use crate::platform::bridge;
use kompoz::json::{Json, JsonElement};
use kompoz::prelude::*;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The latest release (GitHub's API: pre-releases left out).
const LATEST: &str = "https://api.github.com/repos/kasimtmc/Tini/releases/latest";
/// The latest release's page, which the card's button opens.
pub const RELEASE_PAGE: &str = "https://github.com/kasimtmc/Tini/releases/latest";

const FIRST_CHECK: Duration = Duration::from_secs(20);
const CHECK_EVERY: Duration = Duration::from_secs(12 * 3600);

/// What Settings' card says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// Not looked for yet.
    Idle,
    Checking,
    UpToDate,
    /// A newer release: its version.
    Available(String),
    /// A check by hand that couldn't reach GitHub or read its answer.
    Failed,
}

/// This copy's version, as `VERSION` at the repository's root says it.
pub fn current() -> &'static str {
    crate::ui::settings::VERSION.trim()
}

/// A version's numbers and its suffix (`0.4.0-beta.1`: [0, 4, 0] and "beta.1"); a leading `v` is dropped.
fn parts(version: &str) -> Option<(Vec<u64>, &str)> {
    let v = version.trim().trim_start_matches('v');
    let (core, suffix) = v.split_once('-').unwrap_or((v, ""));
    let numbers = core.split('.').map(|n| n.parse().ok()).collect::<Option<Vec<u64>>>()?;
    (!numbers.is_empty()).then_some((numbers, suffix))
}

/// Whether `latest` is newer than `current` (numbers first; with the same numbers a release is newer than its
/// pre-release, two pre-releases by their suffix). An unreadable one is never newer.
pub fn newer(current: &str, latest: &str) -> bool {
    let (Some((a, a_suffix)), Some((b, b_suffix))) = (parts(current), parts(latest)) else { return false };
    let width = a.len().max(b.len());
    let pad = |v: &[u64]| (0..width).map(|i| v.get(i).copied().unwrap_or(0)).collect::<Vec<_>>();
    match pad(&b).cmp(&pad(&a)) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => match (a_suffix.is_empty(), b_suffix.is_empty()) {
            (false, true) => true,
            (false, false) => b_suffix > a_suffix,
            _ => false,
        },
    }
}

/// The version GitHub's latest release answer names (its tag, without the `v`).
pub fn latest_version(body: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(body).ok()?;
    let answer: JsonElement = Json.try_parse_to_json_element(text).ok()?;
    let tag = answer.get("tag_name")?.as_primitive().filter(|p| p.is_string())?.as_str().to_string();
    parts(&tag).map(|_| tag.trim_start_matches('v').to_string())
}

fn state() -> &'static MutableState<Status> {
    static STATE: OnceLock<MutableState<Status>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(Status::Idle))
}

/// What the card says (a state: the UI follows it).
pub fn status() -> Status {
    state().get()
}

static CHECKING: AtomicBool = AtomicBool::new(false);

/// Looks for the latest release on a thread of its own (one at a time). `silent` (the automatic check): a failure
/// keeps what the card said, and a release already found stays shown while it looks.
pub fn check(silent: bool) {
    if CHECKING.swap(true, Ordering::SeqCst) {
        return;
    }
    let before = state().peek();
    if !silent || !matches!(before, Status::Available(_)) {
        state().set(Status::Checking);
    }
    std::thread::spawn(move || {
        let found = bridge().http_get(LATEST).and_then(|body| latest_version(&body));
        let now = match found {
            Some(latest) if newer(current(), &latest) => Status::Available(latest),
            Some(_) => Status::UpToDate,
            None if silent => before,
            None => Status::Failed,
        };
        bridge().log(&format!("updates: checked, {}", match &now {
            Status::Available(_) => "newer",
            Status::UpToDate => "up to date",
            Status::Failed => "failed",
            _ => "kept",
        }));
        state().set(now);
        CHECKING.store(false, Ordering::SeqCst);
    });
}

/// Starts the automatic checks (once, from the app's screen): 20 s after, then every 12 hours, while the setting
/// is on.
pub fn start() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        std::thread::spawn(|| {
            std::thread::sleep(FIRST_CHECK);
            loop {
                if crate::settings::get().update_check {
                    check(true);
                }
                std::thread::sleep(CHECK_EVERY);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_version_is_told_apart() {
        assert!(newer("0.3.0", "0.4.0"));
        assert!(newer("0.3.0", "v0.3.1"));
        assert!(newer("0.9.0", "0.10.0"));
        assert!(newer("0.3", "0.3.1"));
        assert!(!newer("0.3.0", "0.3.0"));
        assert!(!newer("0.4.0", "0.3.9"));
        assert!(!newer("0.3.0", "0.3"));
        // (a release after its pre-release, pre-releases by their suffix)
        assert!(newer("0.4.0-beta.1", "0.4.0"));
        assert!(newer("0.4.0-beta.1", "0.4.0-beta.2"));
        assert!(!newer("0.4.0", "0.4.0-beta.1"));
        // (an unreadable one is never newer)
        assert!(!newer("0.3.0", "latest"));
        assert!(!newer("0.3.0", ""));
    }

    /// (on the network: `cargo test -p tini --lib updates -- --ignored`) GitHub's latest release through the desktop's
    /// client.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore]
    fn the_latest_release_is_read_from_github() {
        use crate::platform::Bridge as _;
        let body = crate::platform::desktop::Desktop.http_get(LATEST).expect("an answer");
        assert!(latest_version(&body).is_some());
    }

    #[test]
    fn the_latest_releases_version_is_read_from_its_tag() {
        let body = br#"{"tag_name": "v0.4.0", "name": "Tini 0.4.0", "html_url": "https://github.com/x"}"#;
        assert_eq!(latest_version(body).as_deref(), Some("0.4.0"));
        assert_eq!(latest_version(br#"{"tag_name": "0.5.0-beta.1"}"#).as_deref(), Some("0.5.0-beta.1"));
        assert_eq!(latest_version(br#"{"message": "Not Found"}"#), None);
        assert_eq!(latest_version(br#"{"tag_name": 4}"#), None);
        assert_eq!(latest_version(br#"{"tag_name": "nightly"}"#), None);
        assert_eq!(latest_version(b"not json"), None);
    }
}
