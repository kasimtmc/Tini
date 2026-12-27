//! Konrul's API on Android: one line to its provider's `request` method (`ContentResolver.call`) and the answer
//! line, the release build's authority first, else its debug build's; the one that answered is asked first after.

use kompoz::prelude::ContentResolverError;
use std::sync::Mutex;

/// The release build's and the debug build's authorities.
pub const AUTHORITIES: [&str; 2] = ["com.plyg.airlink.api", "com.plyg.airlink.debug.api"];

/// What Konrul's answer is when it is there but hasn't let Tını call it (its AIRLINK_API not granted): not the
/// same as Konrul missing.
pub const NOT_ALLOWED: &str = r#"{"id":null,"error":{"code":"not_allowed"}}"#;

/// The authority that answered last.
static LAST: Mutex<&str> = Mutex::new(AUTHORITIES[0]);

/// `line`'s answer through `call` (an authority, the line: the provider's `response`, or what Android threw);
/// none when no Konrul answers.
pub fn request(
    line: &str,
    call: impl Fn(&str, &str) -> Result<Option<String>, ContentResolverError>,
) -> Option<String> {
    let first = *LAST.lock().unwrap_or_else(|e| e.into_inner());
    let order = std::iter::once(first).chain(AUTHORITIES.into_iter().filter(|a| *a != first));
    for authority in order {
        match call(authority, line) {
            Ok(answer) => {
                *LAST.lock().unwrap_or_else(|e| e.into_inner()) = authority;
                return answer.filter(|a| !a.is_empty());
            }
            // (no such provider: the next one)
            Err(ContentResolverError::UnknownAuthority(_)) => {}
            Err(ContentResolverError::Security(_)) => return Some(NOT_ALLOWED.to_string()),
            Err(_) => return None,
        }
    }
    None
}

/// The package of the Konrul that answered last (its debug build's when only that one is installed).
pub fn package() -> &'static str {
    if LAST.lock().unwrap_or_else(|e| e.into_inner()).contains("debug") { "com.plyg.airlink.debug" } else { "com.plyg.airlink" }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn unknown(a: &str) -> ContentResolverError {
        ContentResolverError::UnknownAuthority(a.to_string())
    }

    #[test]
    fn the_release_first_then_the_debug_build_which_is_kept() {
        let asked = RefCell::new(Vec::new());
        let debug_only = |a: &str, l: &str| {
            asked.borrow_mut().push(a.to_string());
            if a.contains("debug") { Ok(Some(format!("answer to {l}"))) } else { Err(unknown(a)) }
        };
        assert_eq!(request("x", debug_only), Some("answer to x".into()));
        assert_eq!(*asked.borrow(), vec![AUTHORITIES[0], AUTHORITIES[1]]);
        assert_eq!(package(), "com.plyg.airlink.debug");
        // (asked first next time)
        asked.borrow_mut().clear();
        assert_eq!(request("y", debug_only), Some("answer to y".into()));
        assert_eq!(*asked.borrow(), vec![AUTHORITIES[1]]);
        // Neither there: none.
        assert_eq!(request("z", |a: &str, _: &str| Err(unknown(a))), None);
        // Refused: Konrul's not_allowed; an empty answer or another throw: none.
        assert_eq!(request("z", |_: &str, _: &str| Err(ContentResolverError::Security("no".into()))), Some(NOT_ALLOWED.into()));
        assert_eq!(request("z", |_: &str, _: &str| Ok(Some(String::new()))), None);
        assert_eq!(request("z", |_: &str, _: &str| Ok(None)), None);
        let thrown = ContentResolverError::Provider { class: "IllegalStateException".into(), message: String::new() };
        assert_eq!(request("z", move |_: &str, _: &str| Err(thrown.clone())), None);
    }
}
