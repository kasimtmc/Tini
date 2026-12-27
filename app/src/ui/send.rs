//! Sending this phone's tracks to another device through Konrul's `SEND_TO_DEVICE` (Sergi's, adapted): straight to
//! the one device online, a dialog to pick among several, Konrul's own choice when none is online (it says why if it
//! can't). What comes back is the transfer's id (the shared bar follows it) or Konrul's error code. And what the fling
//! takes: the playing local track.

use crate::Res;
use crate::konrul::{KonrulState, konrul_state};
use crate::library::library;
use crate::platform::bridge;
use crate::player::player;
use crate::transfers::{self, Kind};
use crate::ui::icons;
use crate::ui::tip::Tip;
use crate::ui::shell::{Message, notify};
use crate::ui::glass::{dialog_shape, overlay_glass};
use kompoz::prelude::*;
use std::sync::Arc;
use std::sync::OnceLock;
use tini_konrul::{Device, SendTarget, send_target};

/// The uris waiting for the user to pick the device they go to (a state: the dialog follows it).
fn pending() -> &'static MutableState<Option<Vec<String>>> {
    static STATE: OnceLock<MutableState<Option<Vec<String>>>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(None))
}

/// Whether the picker is asking.
pub fn picking() -> bool {
    pending().get().is_some()
}

/// Where a send goes now, or `Hidden` while Konrul gives no paired device.
fn target() -> SendTarget {
    match konrul_state() {
        KonrulState::Ready(list) => send_target(&list),
        _ => SendTarget::Hidden,
    }
}

/// Whether the send buttons show: Konrul is there with a paired device (a state read: the UI follows it).
pub fn can_send() -> bool {
    target() != SendTarget::Hidden
}

/// Whether a send may start now: not while a transfer runs (one at a time; the buttons are disabled meanwhile).
fn free() -> bool {
    transfers::running().is_none()
}

/// Sends the phone's tracks `ids` (a remote one is not on this phone: skipped): straight away, or after the picker.
/// Nothing while a transfer runs.
pub fn send(ids: Vec<i64>) {
    if !free() {
        return;
    }
    let lib = library();
    let uris: Vec<String> = ids.iter().filter(|id| **id > 0).filter_map(|id| lib.get(*id)).map(|t| t.uri.clone()).collect();
    if uris.is_empty() {
        return;
    }
    match target() {
        SendTarget::Hidden => {}
        SendTarget::Direct(id) => bridge().send_to_device(&uris, Some(&id)),
        SendTarget::Fallback => bridge().send_to_device(&uris, None),
        SendTarget::Pick => pending().set(Some(uris)),
    }
}

/// Konrul answered the send: the transfer it started (the bar follows it), or the code of why it didn't. Neither:
/// the user left Konrul's screen, and nothing is said.
pub fn sent(transfer_id: Option<String>, error: Option<String>) {
    match (transfer_id, error) {
        (Some(id), _) => {
            transfers::follow(Kind::Send, &id);
        }
        (None, Some(code)) => notify(Message::TransferFailed(code)),
        (None, None) => {}
    }
}

/// The picker while one asks: the online devices, a tap sends to it. In the shell.
#[kompozable]
pub fn SendPicker() {
    let Some(uris) = pending().get() else { return };
    let online: Vec<Device> = match konrul_state() {
        KonrulState::Ready(list) => list.into_iter().filter(|d| d.online).collect(),
        _ => Vec::new(),
    };
    AlertDialog(
        container_color = Color::Transparent, tonal_elevation = 0.dp(), modifier = overlay_glass(Modifier, dialog_shape()), shape = Arc::new(dialog_shape()),
        on_dismiss_request = || pending().set(None),
        confirm_button = || TextButton(on_click = || pending().set(None), content = || Text(string_resource(Res::string::cancel()))),
        title = Some(std::rc::Rc::new(|| Text(string_resource(Res::string::send_to()))) as std::rc::Rc<dyn Fn()>),
        text = Some(std::rc::Rc::new(move || {
            let (uris, online) = (uris.clone(), online.clone());
            Column(content = move || {
                for d in online.clone() {
                    let (uris, id, phone) = (uris.clone(), d.id.clone(), d.platform == "android");
                    let name = d.name.clone();
                    Row(
                        modifier = Modifier.fill_max_width().clickable(on_click = move || {
                            pending().set(None);
                            if free() {
                                bridge().send_to_device(&uris, Some(&id));
                            }
                        }).padding_hv(8.dp(), 12.dp()),
                        vertical_alignment = Alignment::CenterVertically,
                        horizontal_arrangement = Arrangement::spaced_by(16.dp()),
                        content = move || {
                            VectorIcon(if phone { icons::mobile() } else { icons::desktop() }, None);
                            Text(name.clone(), max_lines = 1, overflow = TextOverflow::Ellipsis);
                        },
                    );
                }
            });
        }) as std::rc::Rc<dyn Fn()>),
    );
}

/// Tells the bridge what the fling may take whenever the playing local track changes. In the root, always composed.
#[kompozable]
pub fn ShownPublisher() {
    let shown = player().shown();
    LaunchedEffect(shown.clone(), async move { bridge().set_shown(shown) });
}

/// The send button of the page bars: a tap sends `ids`. Not there while there is nowhere to send; disabled while a
/// transfer runs.
#[kompozable]
pub fn SendButton(ids: std::rc::Rc<Vec<i64>>) {
    if !can_send() {
        return;
    }
    let name = string_resource(Res::string::send_to());
    Tip(name.clone(), move || {
        let (ids, name) = (ids.clone(), name.clone());
        IconButton(
            on_click = move || send(ids.to_vec()),
            enabled = free(),
            content = move || VectorIcon(icons::paper_plane(), Some(name.clone())),
        );
    });
}
