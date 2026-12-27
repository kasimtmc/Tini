//! The tests' JSON: `json!` writes an element in JSON's own syntax (objects, arrays, `null`, and any Rust value an
//! element is made of in between), [`At`] reads a member of one (null when it isn't there), as Konrul's fakes need.

#![allow(dead_code, unused_macros)]

use kompoz::prelude::JsonElement;

/// An element in JSON's syntax: `json!({ "id": id, "paths": [path], "body": encode(&m) })`.
macro_rules! json {
    (null) => {
        kompoz::prelude::JsonElement::default()
    };
    ([ $($tt:tt)* ]) => {
        kompoz::prelude::JsonElement::from(json_array!([] $($tt)*))
    };
    ({}) => {
        kompoz::prelude::JsonElement::from(kompoz::prelude::JsonObject::default())
    };
    ({ $($tt:tt)* }) => {
        kompoz::prelude::JsonElement::from(kompoz::prelude::build_json_object(|o| {
            json_members!(o; $($tt)*);
        }))
    };
    ($e:expr) => {
        kompoz::prelude::JsonElement::from($e)
    };
}

/// An array's elements, one at a time (`done`: the ones read so far).
macro_rules! json_array {
    ([$($done:expr),*]) => {
        kompoz::prelude::JsonArray::new(Vec::<kompoz::prelude::JsonElement>::from([$($done),*]))
    };
    ([$($done:expr),*] null $(, $($rest:tt)*)?) => {
        json_array!([$($done,)* json!(null)] $($($rest)*)?)
    };
    ([$($done:expr),*] [ $($v:tt)* ] $(, $($rest:tt)*)?) => {
        json_array!([$($done,)* json!([ $($v)* ])] $($($rest)*)?)
    };
    ([$($done:expr),*] { $($v:tt)* } $(, $($rest:tt)*)?) => {
        json_array!([$($done,)* json!({ $($v)* })] $($($rest)*)?)
    };
    ([$($done:expr),*] $v:expr $(, $($rest:tt)*)?) => {
        json_array!([$($done,)* json!($v)] $($($rest)*)?)
    };
}

/// An object's members, put one at a time in the order written.
macro_rules! json_members {
    ($o:ident;) => {};
    ($o:ident; $k:literal : null $(, $($rest:tt)*)?) => {
        $o.put($k, json!(null));
        json_members!($o; $($($rest)*)?);
    };
    ($o:ident; $k:literal : [ $($v:tt)* ] $(, $($rest:tt)*)?) => {
        $o.put($k, json!([ $($v)* ]));
        json_members!($o; $($($rest)*)?);
    };
    ($o:ident; $k:literal : { $($v:tt)* } $(, $($rest:tt)*)?) => {
        $o.put($k, json!({ $($v)* }));
        json_members!($o; $($($rest)*)?);
    };
    ($o:ident; $k:literal : $v:expr $(, $($rest:tt)*)?) => {
        $o.put($k, json!($v));
        json_members!($o; $($($rest)*)?);
    };
}

/// A member of an element, and what a primitive holds.
pub trait At {
    /// The member `key` (null when there is none, or this isn't an object).
    fn at(&self, key: &str) -> JsonElement;
    /// A string's text.
    fn str(&self) -> Option<&str>;
    /// A whole number at least 0.
    fn u64(&self) -> Option<u64>;
}

impl At for JsonElement {
    fn at(&self, key: &str) -> JsonElement {
        self.get(key).cloned().unwrap_or_default()
    }

    fn str(&self) -> Option<&str> {
        tini_konrul::json::string(Some(self))
    }

    fn u64(&self) -> Option<u64> {
        tini_konrul::json::unsigned(Some(self))
    }
}
