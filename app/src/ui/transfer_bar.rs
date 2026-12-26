//! The running transfer as a bar over the bottom (Sergi's, adapted): its name, a progress bar, and cancel.

use crate::Res;
use crate::transfers::{self, Kind, Running};
use kompoz::prelude::*;

/// The bar of `running` (a transfer Konrul has not told about yet shows an indeterminate bar).
#[kompozable]
pub fn TransferBar(running: Running, modifier: Modifier) {
    let label = match running.kind {
        Kind::Download => Res::string::downloading(),
        Kind::Send => Res::string::sending(),
    };
    let name = running.transfer.as_ref().map(|t| t.name.clone()).unwrap_or_default();
    let fraction = running.transfer.as_ref().and_then(|t| t.fraction());
    Surface(
        modifier = modifier,
        shape = std::sync::Arc::new(RoundedCornerShape(16.dp())),
        tonal_elevation = 3.dp(),
        content = move || {
            let name = name.clone();
            Column(modifier = Modifier.fill_max_width().padding_hv(16.dp(), 8.dp()), content = move || {
                let name = name.clone();
                Row(modifier = Modifier.fill_max_width(), vertical_alignment = Alignment::CenterVertically, content = move || {
                    Text(
                        string_resource_formatted(label.clone(), &[&name]),
                        max_lines = 1,
                        overflow = TextOverflow::Ellipsis,
                        style = MaterialTheme::typography().body_medium,
                        modifier = Modifier.weight(1.0),
                    );
                    TextButton(on_click = transfers::cancel, content = || Text(string_resource(Res::string::cancel())));
                });
                match fraction {
                    Some(f) => LinearProgressIndicator(progress = move || f, modifier = Modifier.fill_max_width()),
                    None => IndeterminateLinearProgressIndicator(modifier = Modifier.fill_max_width()),
                }
            });
        },
    );
}
