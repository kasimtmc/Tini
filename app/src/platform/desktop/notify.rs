//! The desktop's questions by notification ([`Bridge::ask`](super::super::Bridge::ask)): KompozR's notifications
//! (`org.freedesktop.Notifications`, the portal's inside Flatpak), with Allow and Refuse buttons, shown under the
//! question's id. They are asked from the relay's thread and shown on the UI thread (KompozR's notifications are
//! its): queued here, shown by [`QuestionNotifications`]; a button pressed comes back to it, as the trust's answer.

use crate::remote::trust;
use kompoz::notifications::{
    NotificationAction, NotificationActionEvent, NotificationActionHandler, NotificationManager, NotificationType,
};
use kompoz::prelude::*;
use std::sync::{Mutex, OnceLock};

/// The buttons' ids.
const ALLOW: &str = "allow";
const REFUSE: &str = "refuse";

enum Job {
    Ask { id: i32, question: String, allow: String, refuse: String },
    Unask(i32),
}

static JOBS: Mutex<Vec<Job>> = Mutex::new(Vec::new());

/// One more each time a job is queued.
fn queued() -> &'static MutableState<u64> {
    static STATE: OnceLock<MutableState<u64>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(0))
}

fn push(job: Job) {
    JOBS.lock().unwrap_or_else(|e| e.into_inner()).push(job);
    let q = queued();
    q.set(q.peek().wrapping_add(1));
}

/// Question `id` shown by a notification (from any thread).
pub fn ask(id: u64, question: &str, allow: &str, refuse: &str) {
    let Ok(id) = i32::try_from(id) else { return };
    push(Job::Ask { id, question: question.into(), allow: allow.into(), refuse: refuse.into() });
}

/// Question `id`'s notification taken away (from any thread).
pub fn unask(id: u64) {
    if let Ok(id) = i32::try_from(id) {
        push(Job::Unask(id));
    }
}

/// A button of a question's notification pressed: the trust's answer.
fn on_action(e: NotificationActionEvent) {
    let Ok(id) = u64::try_from(e.notification_id) else { return };
    match e.action_id.as_str() {
        ALLOW => trust::answered(id, true),
        REFUSE => trust::answered(id, false),
        // (the notification itself clicked: the app's dialog asks it as the window comes forward)
        _ => {}
    }
}

/// Shows and takes away the questions' notifications, and hands their buttons to the trust. Composed always.
#[kompozable]
pub fn QuestionNotifications() {
    let asked = queued().get();
    LaunchedEffect(asked, async move {
        let jobs: Vec<Job> = std::mem::take(&mut *JOBS.lock().unwrap_or_else(|e| e.into_inner()));
        let manager = NotificationManager::default();
        for job in jobs {
            match job {
                Job::Ask { id, question, allow, refuse } => {
                    let mut n = Notification::new(crate::TITLE, question, NotificationType::None);
                    n.actions = vec![
                        NotificationAction { id: ALLOW.into(), title: allow },
                        NotificationAction { id: REFUSE.into(), title: refuse },
                    ];
                    manager.notify(id, n);
                }
                Job::Unask(id) => manager.cancel(id),
            }
        }
    });
    NotificationActionHandler(on_action = on_action);
}
