//! Konrul's API 5 as Tını speaks it, free of any platform: request lines and answers, the paired devices, the audio
//! `media.list` pages with their remote tracks, and transfers. Adapted from Sergi's Konrul code.

mod devices;
pub mod json;
mod protocol;
mod remote;
mod remote_play;
mod transfer;

pub use devices::{Device, SendTarget, devices, send_target};
pub use protocol::{API_VERSION, Reason, answer, base64, reason, request_line};
pub use remote_play::{Ack, Action, Bye, CONTROLLER, Control, Item, MAX_PATHS, Message, Play, PlayRemote, RECEIVER, Side, State, decode, encode};
pub use remote::{Page, RemoteTrack, is_remote_uri, mime_for, next_offset, page, parse_remote_uri, remote_album_id, remote_id, remote_uri};
pub use transfer::{Transfer, TransferState, find_transfer, got_paths, transfer};
