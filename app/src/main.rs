//! Tını as a desktop program: one window showing the app (a development host in this version).
//!
//! ```text
//! cargo run
//! KOMPOZ_HEADLESS=1 KOMPOZ_SCRIPT="wait 30; shot shot.png; quit" cargo run    (without a display)
//! ```

use kompoz::prelude::*;
use std::process::ExitCode;

fn main() -> ExitCode {
    // (its id Cargo.toml's: the one its packages have, so the desktop shows their name and icon for its window)
    App::new("Tını").id(kompoz::app_id!()).single_instance(true).size(1100.dp(), 760.dp()).run(tini::App)
}
