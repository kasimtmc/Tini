//! Tını as a desktop program: one window showing the app (a development host in this version), the desktop's own
//! title bar kept, its inside frosted glass (Yurt's design line: the system blurs what is behind the window, the app
//! lays a tint over it). Space plays and pauses; the media keys and the system's player panel reach the player
//! through MPRIS (`tini::media_keys`).
//!
//! ```text
//! cargo run
//! KOMPOZ_HEADLESS=1 KOMPOZ_SCRIPT="wait 30; shot shot.png; quit" cargo run    (without a display)
//! ```

use kompoz::prelude::*;
use kompoz::ui::window::{WindowBackdrop, WindowFrameStyle, WindowPlacement, WindowPosition, WindowState};
use std::process::ExitCode;

fn main() -> ExitCode {
    let state = WindowState::new(
        WindowPlacement::Floating,
        false,
        WindowPosition::PlatformDefault,
        DpSize(1100.dp(), 760.dp()),
    );
    // (its id Cargo.toml's and its icon icons/*.png: the ones its packages have, so the desktop shows their name and
    // icon for its window; the system's frame and title bar kept, transparent inside with the system's blur behind it)
    App::new(tini::TITLE).id(kompoz::app_id!()).icon_bytes(kompoz::app_icon!()).single_instance(true).application(
        move |app: &ApplicationScope| {
            let (state, closer) = (state.clone(), app.clone());
            kompozable_block!({
                Window(
                    on_close_request = move || closer.exit_application(),
                    state = state,
                    visible = true,
                    title = tini::TITLE.to_string(),
                    icon = None,
                    undecorated = false,
                    transparent = true,
                    resizable = true,
                    enabled = true,
                    focusable = true,
                    always_on_top = false,
                    backdrop = WindowBackdrop::Blur,
                    frame_style = WindowFrameStyle::None,
                    // (KompozR's own frame and title bar where the desktop asks apps for one: Yurt's sessions, or
                    // KOMPOZ_OWN_FRAME=1; the system's frame everywhere else)
                    own_frame = true,
                    // (before the focused path: Space held is one press; after it: Space plays or pauses, unless a
                    // text field has the focus)
                    on_preview_key_event = tini::ui::shell::window_key_preview,
                    on_key_event = tini::ui::shell::window_key,
                    // (other devices' messages listened to from the start, before the library or a screen of it: a
                    // Konrul that started Tını gives the message it held on Tını's first request; in the first
                    // instance only)
                    content = move |_: &FrameWindowScope| {
                        tini::remote::wake();
                        tini::App();
                    },
                );
            });
        },
    )
}
