//! A JSON member's value as the kind it should be (none for another kind, and for null): strings only as strings,
//! numbers only as numbers, booleans only as booleans — as strictly as the Tını before read them, so a body it
//! refused is refused here too.

use kompoz_json::{JsonArray, JsonElement, JsonPrimitive};

/// A number or a boolean as written (not a string, not null).
fn literal(v: Option<&JsonElement>) -> Option<&JsonPrimitive> {
    v?.as_primitive().filter(|p| !p.is_string() && !p.is_null())
}

/// A whole number as written (no fraction, no exponent: as the Tını before took one), in i128 for u64's and i64's.
fn whole(v: Option<&JsonElement>) -> Option<i128> {
    literal(v)?.as_str().parse().ok()
}

/// A string's text.
pub fn string(v: Option<&JsonElement>) -> Option<&str> {
    v?.as_primitive().filter(|p| p.is_string()).map(|p| p.as_str())
}

/// A whole number at least 0.
pub fn unsigned(v: Option<&JsonElement>) -> Option<u64> {
    whole(v).and_then(|n| u64::try_from(n).ok())
}

/// A whole number.
pub fn signed(v: Option<&JsonElement>) -> Option<i64> {
    whole(v).and_then(|n| i64::try_from(n).ok())
}

/// A number, whole or not (a finite one: the Tını before refused one too large for an f64).
pub fn number(v: Option<&JsonElement>) -> Option<f64> {
    literal(v)?.as_str().parse::<f64>().ok().filter(|n| n.is_finite())
}

/// A boolean.
pub fn flag(v: Option<&JsonElement>) -> Option<bool> {
    match literal(v)?.as_str() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// An array.
pub fn array(v: Option<&JsonElement>) -> Option<&JsonArray> {
    v?.as_array()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kompoz_json::Json;

    #[test]
    fn each_kind_is_read_only_as_itself() {
        let v = Json.parse_to_json_element(
            r#"{"s":"12","n":12,"neg":-3,"f":1.5,"e":1e3,"big":18446744073709551615,"b":true,"bs":"true","z":null,"a":[1],"o":{}}"#,
        );
        assert_eq!(string(v.get("s")), Some("12"));
        assert_eq!(string(v.get("n")), None);
        assert_eq!(string(v.get("z")), None);
        assert_eq!(unsigned(v.get("n")), Some(12));
        assert_eq!(unsigned(v.get("s")), None);
        assert_eq!(unsigned(v.get("neg")), None);
        assert_eq!(unsigned(v.get("f")), None);
        assert_eq!(unsigned(v.get("e")), None);
        assert_eq!(unsigned(v.get("big")), Some(u64::MAX));
        assert_eq!(unsigned(v.get("b")), None);
        assert_eq!(unsigned(v.get("z")), None);
        assert_eq!(signed(v.get("neg")), Some(-3));
        assert_eq!(signed(v.get("f")), None);
        assert_eq!(signed(v.get("big")), None);
        assert_eq!(number(v.get("f")), Some(1.5));
        assert_eq!(number(v.get("n")), Some(12.0));
        assert_eq!(number(v.get("e")), Some(1000.0));
        assert_eq!(number(v.get("s")), None);
        assert_eq!(number(v.get("b")), None);
        assert_eq!(flag(v.get("b")), Some(true));
        assert_eq!(flag(v.get("bs")), None);
        assert_eq!(flag(v.get("n")), None);
        assert_eq!(flag(v.get("missing")), None);
        assert_eq!(array(v.get("a")).map(|a| a.len()), Some(1));
        assert!(array(v.get("o")).is_none());
        // (too large for an f64: refused, as before)
        assert_eq!(number(Json.parse_to_json_element("[1e400]").as_array().and_then(|a| a.first())), None);
    }
}
