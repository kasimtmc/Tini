//! The paired devices (`devices`).

use crate::json::{flag, string};
use kompoz_json::JsonElement;

/// A paired device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub online: bool,
    pub takes_fling: bool,
}

/// The devices of a `devices` result; rows without an id are skipped.
pub fn devices(v: &JsonElement) -> Vec<Device> {
    let text = |d: &JsonElement, k: &str| string(d.get(k)).unwrap_or_default().to_string();
    let flag = |d: &JsonElement, k: &str| flag(d.get(k)).unwrap_or(false);
    v.as_array()
        .map(|a| {
            a.iter()
                .filter(|d| !text(d, "id").is_empty())
                .map(|d| Device { id: text(d, "id"), name: text(d, "name"), platform: text(d, "platform"), online: flag(d, "online"), takes_fling: flag(d, "takes_fling") })
                .collect()
        })
        .unwrap_or_default()
}

/// What "Send to device" does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendTarget {
    /// No paired device: no button.
    Hidden,
    /// One device online: straight to it.
    Direct(String),
    /// Several online: the user picks.
    Pick,
    /// None online: Konrul's own choice, which says why if it can't.
    Fallback,
}

/// Sergi's rule for the send button.
pub fn send_target(devices: &[Device]) -> SendTarget {
    if devices.is_empty() {
        return SendTarget::Hidden;
    }
    let online: Vec<&Device> = devices.iter().filter(|d| d.online).collect();
    match online.as_slice() {
        [] => SendTarget::Fallback,
        [one] => SendTarget::Direct(one.id.clone()),
        _ => SendTarget::Pick,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kompoz_json::Json;

    fn d(id: &str, online: bool) -> Device {
        Device { id: id.into(), name: id.into(), platform: "linux".into(), online, takes_fling: false }
    }

    #[test]
    fn devices_skip_empty_ids() {
        let v = Json.parse_to_json_element(
            r#"[
            { "id": "p1", "name": "Phone", "platform": "android", "online": true, "takes_fling": true },
            { "id": "", "name": "Ghost" },
            { "id": "c1" }
        ]"#,
        );
        let ds = devices(&v);
        assert_eq!(ds.len(), 2);
        assert_eq!(ds[0], Device { id: "p1".into(), name: "Phone".into(), platform: "android".into(), online: true, takes_fling: true });
        assert!(!ds[1].online);
        assert!(devices(&Json.parse_to_json_element("{}")).is_empty());
    }

    #[test]
    fn send_target_rules() {
        assert_eq!(send_target(&[]), SendTarget::Hidden);
        assert_eq!(send_target(&[d("a", true), d("b", false)]), SendTarget::Direct("a".into()));
        assert_eq!(send_target(&[d("a", true), d("b", true)]), SendTarget::Pick);
        assert_eq!(send_target(&[d("a", false)]), SendTarget::Fallback);
    }
}
