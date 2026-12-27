//! The question another device's wish to control this Tını makes ([`crate::remote::trust`]): a dialog, "<device>
//! wants to control Tını on this device." with Allow and Refuse, the oldest question first, until it is answered
//! (also when a notification asked it: Android may not have let it show). On the desktop it tells the trust whether
//! the window is in front, and shows the platform's notifications of the questions.

use crate::Res;
use crate::remote::trust::{self, Question};
use crate::ui::glass::{dialog_shape, overlay_glass};
use kompoz::prelude::*;
use std::rc::Rc;
use std::sync::Arc;

/// The tag of the question's dialog, for tests.
pub const QUESTION_TAG: &str = "remote-question";

/// In the root, always composed.
#[kompozable]
pub fn RemoteQuestion() {
    let questions = trust::questions();
    InFront(!questions.is_empty());
    PlatformQuestions();
    let Some(q) = questions.first().cloned() else { return };
    key(&q.id.to_string(), move || QuestionDialog(q.clone()));
}

#[kompozable]
fn QuestionDialog(q: Question) {
    let (id, allow_device, refuse_device) = (q.id, q.device.clone(), q.device.clone());
    AlertDialog(
        container_color = Color::Transparent, tonal_elevation = 0.dp(), modifier = overlay_glass(Modifier.test_tag(QUESTION_TAG), dialog_shape()), shape = Arc::new(dialog_shape()),
        // (an answer is needed: a tap beside it leaves it up)
        on_dismiss_request = || {},
        confirm_button = move || {
            let device = allow_device.clone();
            TextButton(on_click = move || trust::answered(id, &device, true), content = || Text(string_resource(Res::string::allow())));
        },
        dismiss_button = Some(Rc::new(move || {
            let device = refuse_device.clone();
            TextButton(on_click = move || trust::answered(id, &device, false), content = || Text(string_resource(Res::string::refuse())));
        }) as Rc<dyn Fn()>),
        text = Some(Rc::new(move || {
            Text(string_resource_formatted(Res::string::control_question(), &[&q.name]));
        }) as Rc<dyn Fn()>),
    );
}

/// The desktop's window focused or not, told to the trust (not while a question is up: its dialog holds the focus
/// then). Android's activity tells it itself.
#[cfg(not(target_os = "android"))]
#[kompozable]
fn InFront(asking: bool) {
    let focused = LocalWindowInfo.current().is_window_focused();
    LaunchedEffect((focused, asking), async move {
        if !asking {
            trust::set_in_front(focused);
        }
    });
}

#[cfg(target_os = "android")]
#[kompozable]
fn InFront(_asking: bool) {}

/// The desktop's notifications of the questions (KompozR's: freedesktop's, with their buttons).
#[cfg(not(target_os = "android"))]
#[kompozable]
fn PlatformQuestions() {
    crate::platform::desktop::notify::QuestionNotifications();
}

/// Android's are TiniBridge's.
#[cfg(target_os = "android")]
#[kompozable]
fn PlatformQuestions() {}
