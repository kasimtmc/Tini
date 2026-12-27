//! Transfers (`transfers`, and the `files.got` event of a download).

use crate::json::{array, string, unsigned};
use kompoz_json::JsonElement;

/// Where a transfer is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferState {
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

/// A transfer row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transfer {
    pub id: String,
    /// Where it goes or comes from (a device id; empty when Konrul doesn't say).
    pub device: String,
    pub name: String,
    pub files_done: u32,
    pub files_total: u32,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub state: TransferState,
    pub error: Option<String>,
}

fn text(v: &JsonElement, key: &str) -> String {
    string(v.get(key)).unwrap_or_default().to_string()
}

fn number(v: &JsonElement, key: &str) -> u64 {
    unsigned(v.get(key)).unwrap_or(0)
}

/// A transfer row, or `None` without an id or with an unknown state.
pub fn transfer(v: &JsonElement) -> Option<Transfer> {
    let id = text(v, "id");
    let state = match string(v.get("state"))? {
        "queued" => TransferState::Queued,
        "running" => TransferState::Running,
        "done" => TransferState::Done,
        "failed" => TransferState::Failed,
        "cancelled" => TransferState::Cancelled,
        _ => return None,
    };
    (!id.is_empty()).then(|| Transfer {
        id,
        device: text(v, "device_id"),
        name: text(v, "name"),
        files_done: number(v, "files_done") as u32,
        files_total: number(v, "files_total") as u32,
        bytes_done: number(v, "bytes_done"),
        bytes_total: number(v, "bytes_total"),
        state,
        error: Some(text(v, "error")).filter(|s| !s.is_empty()),
    })
}

impl Transfer {
    /// 0..=1, or `None` while the size isn't known or nothing moves yet (queued: the other device hasn't accepted).
    pub fn fraction(&self) -> Option<f32> {
        (self.bytes_total > 0 && self.state != TransferState::Queued).then(|| (self.bytes_done as f64 / self.bytes_total as f64).clamp(0.0, 1.0) as f32)
    }

    pub fn is_finished(&self) -> bool {
        matches!(self.state, TransferState::Done | TransferState::Failed | TransferState::Cancelled)
    }
}

/// The transfer with `id` in a `transfers` result.
pub fn find_transfer(transfers: &JsonElement, id: &str) -> Option<Transfer> {
    transfers.as_array()?.iter().filter_map(transfer).find(|t| t.id == id)
}

/// The final paths of a `files.got` event for `transfer_id` among `events`' result.
pub fn got_paths(events: &JsonElement, transfer_id: &str) -> Option<Vec<String>> {
    let e = events.as_array()?.iter().find(|e| text(e, "event") == "files.got" && text(e, "transfer_id") == transfer_id)?;
    Some(array(e.get("paths"))?.iter().filter_map(|p| string(Some(p)).map(String::from)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kompoz_json::Json;

    fn json(text: &str) -> JsonElement {
        Json.parse_to_json_element(text)
    }

    #[test]
    fn transfer_rows_and_fraction() {
        let t = transfer(&json(r#"{
            "id": "t1", "device_id": "p1", "name": "a.flac", "files_done": 1, "files_total": 2,
            "bytes_done": 50, "bytes_total": 100, "state": "running", "error": "", "direction": "outgoing", "origin": "api"
        }"#))
        .unwrap();
        assert_eq!((t.id.as_str(), t.files_total, t.state, t.error.as_deref()), ("t1", 2, TransferState::Running, None));
        assert_eq!(t.fraction(), Some(0.5));
        assert_eq!(t.device, "p1");
        assert!(!t.is_finished());
        assert!(transfer(&json(r#"{ "id": "t1", "state": "odd" }"#)).is_none());
        let q = transfer(&json(r#"{ "id": "t2", "state": "queued", "bytes_total": 10 }"#)).unwrap();
        assert_eq!(q.fraction(), None);
        let f = transfer(&json(r#"{ "id": "t3", "state": "failed", "error": "disk_full" }"#)).unwrap();
        assert!(f.is_finished());
        assert_eq!(f.error.as_deref(), Some("disk_full"));
    }

    #[test]
    fn find_transfer_by_id() {
        let all = json(r#"[{ "id": "t1", "state": "done" }, { "id": "t2", "state": "running" }]"#);
        assert_eq!(find_transfer(&all, "t2").unwrap().state, TransferState::Running);
        assert!(find_transfer(&all, "t9").is_none());
        assert!(find_transfer(&json(r#"{}"#), "t1").is_none());
    }

    #[test]
    fn got_paths_picks_the_transfer() {
        let ev = json(r#"[
            { "event": "files.got", "transfer_id": "t2", "paths": ["/a"] },
            { "event": "files.got", "transfer_id": "t1", "paths": ["/b"] }
        ]"#);
        assert_eq!(got_paths(&ev, "t1"), Some(vec!["/b".to_string()]));
        assert_eq!(got_paths(&ev, "t9"), None);
    }
}
