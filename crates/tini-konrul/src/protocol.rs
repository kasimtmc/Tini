//! Request lines and answers (Konrul's API 5: one JSON line a request, one an answer).

use crate::json::string;
use kompoz_json::{Json, JsonElement, build_json_object};

/// The API's version Tını needs (`media.*`, `files.stream`, `files.get`, `transfers`).
pub const API_VERSION: u32 = 5;

/// A request line: one line, no `\n`.
pub fn request_line(id: u64, method: &str, params: impl Into<JsonElement>) -> String {
    build_json_object(|o| {
        o.put("id", id);
        o.put("method", method);
        o.put("params", params);
    })
    .to_string()
}

/// An answer line's result, or its error code (`bad_answer` when the line is not an answer).
pub fn answer(line: &str) -> Result<JsonElement, String> {
    let v = Json.try_parse_to_json_element(line.trim()).map_err(|_| "bad_answer".to_string())?;
    if let Some(e) = v.get("error") {
        return Err(string(e.get("code")).unwrap_or("error").to_string());
    }
    v.get("result").cloned().ok_or_else(|| "bad_answer".to_string())
}

/// A base64 field's bytes (`files.read`'s `data`), in the standard or the url-safe alphabet.
pub fn base64(v: &JsonElement, key: &str) -> Option<Vec<u8>> {
    decode64(string(v.get(key))?)
}

fn decode64(s: &str) -> Option<Vec<u8>> {
    fn value(c: u8) -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        } as u32)
    }
    let clean: Vec<u8> = s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=').collect();
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    for chunk in clean.chunks(4) {
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            n |= value(c)? << (18 - 6 * i);
        }
        match chunk.len() {
            4 => out.extend_from_slice(&[(n >> 16) as u8, (n >> 8) as u8, n as u8]),
            3 => out.extend_from_slice(&[(n >> 16) as u8, (n >> 8) as u8]),
            2 => out.push((n >> 16) as u8),
            _ => return None,
        }
    }
    Some(out)
}

/// Why Konrul can't give something, from an error code (`not_running` = the bridge had no Konrul).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    NotInstalled,
    NotReady,
    NotAllowed,
    Offline,
    NotShared,
    NoPermission,
    Timeout,
    Other,
}

/// The reason an error code stands for.
pub fn reason(code: &str) -> Reason {
    match code {
        "not_running" => Reason::NotInstalled,
        "not_ready" => Reason::NotReady,
        "apps_disabled" | "asking" | "denied" | "not_allowed" => Reason::NotAllowed,
        "not_paired" | "device_offline" | "no_device" => Reason::Offline,
        "not_shared" => Reason::NotShared,
        "no_permission" => Reason::NoPermission,
        "timeout" => Reason::Timeout,
        _ => Reason::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kompoz_json::JsonObject;

    fn json(text: &str) -> JsonElement {
        Json.parse_to_json_element(text)
    }

    #[test]
    fn a_request_is_one_json_line() {
        let l = request_line(7, "media.list", json(r#"{ "device": "d1", "offset": 0 }"#));
        assert!(!l.contains('\n'));
        let v = json(&l);
        assert_eq!(v.get("id"), Some(&JsonElement::from(7)));
        assert_eq!(string(v.get("method")), Some("media.list"));
        assert_eq!(v.get("params").and_then(|p| string(p.get("device"))), Some("d1"));
        // (no params: an empty object, as before)
        assert_eq!(request_line(1, "devices", JsonObject::default()), r#"{"id":1,"method":"devices","params":{}}"#);
    }

    #[test]
    fn answers_give_result_or_code() {
        assert_eq!(answer(r#"{"id":1,"result":{"x":2}}"#), Ok(json(r#"{ "x": 2 }"#)));
        assert_eq!(answer(r#"{"id":1,"error":{"code":"not_shared"}}"#), Err("not_shared".into()));
        assert_eq!(answer("nonsense"), Err("bad_answer".into()));
    }

    #[test]
    fn base64_both_alphabets() {
        assert_eq!(base64(&json(r#"{ "image": "aGVsbG8=" }"#), "image"), Some(b"hello".to_vec()));
        assert_eq!(base64(&json(r#"{ "data": "aGk" }"#), "data"), Some(b"hi".to_vec()));
        assert_eq!(base64(&json(r#"{ "data": "" }"#), "data"), Some(Vec::new()));
        assert_eq!(base64(&json(r#"{ "data": "@@" }"#), "data"), None);
        assert_eq!(base64(&json(r#"{ "d": "-_8=" }"#), "d"), Some(vec![0xfb, 0xff]));
        assert_eq!(base64(&json(r#"{ "d": "+/8=" }"#), "d"), Some(vec![0xfb, 0xff]));
    }

    #[test]
    fn reasons_from_codes() {
        let rows = [
            ("not_running", Reason::NotInstalled),
            ("not_ready", Reason::NotReady),
            ("apps_disabled", Reason::NotAllowed),
            ("asking", Reason::NotAllowed),
            ("denied", Reason::NotAllowed),
            ("not_allowed", Reason::NotAllowed),
            ("not_paired", Reason::Offline),
            ("device_offline", Reason::Offline),
            ("no_device", Reason::Offline),
            ("not_shared", Reason::NotShared),
            ("no_permission", Reason::NoPermission),
            ("timeout", Reason::Timeout),
            ("bad_answer", Reason::Other),
            ("whatever", Reason::Other),
        ];
        for (code, want) in rows {
            assert_eq!(reason(code), want, "{code}");
        }
    }
}
