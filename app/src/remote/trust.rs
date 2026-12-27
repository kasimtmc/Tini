//! Whether another device may control this Tını. Until the asking (once per device) comes, every device may.

/// What this Tını says to a device that wants to control it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Allowed,
    Refused,
    /// Being asked: the answer comes later.
    Pending,
}

/// Whether `device` (a Konrul device id) may control this Tını.
pub fn decide(_device: &str) -> Decision {
    Decision::Allowed
}
