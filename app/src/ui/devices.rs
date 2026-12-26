//! The Devices tab: Konrul's paired devices, or why there are none to show. A device's page is another's (it opens
//! from a row, online or not).

use crate::Res;
use crate::konrul::{KonrulState, konrul_state, read_devices, set_konrul_state};
use crate::ui::lists::ListHeader;
use crate::ui::shell::{BackBar, Screen, push};
use kompoz::prelude::*;
use tini_konrul::{Device, Reason};

/// How often the devices are asked for again while they show (a device comes online, or goes away).
const REFRESH_MS: u64 = 10_000;

/// Asks Konrul for the devices at once and every [`REFRESH_MS`], on a worker, while it is in the composition (the
/// shell has it while the Devices tab or a device's page shows).
#[kompozable]
pub fn KonrulWatcher() {
    LaunchedEffect((), async move {
        loop {
            let state = with_context_background(Dispatchers::IO, || async { read_devices() }).await;
            set_konrul_state(state);
            delay_ms(REFRESH_MS).await;
        }
    });
}

/// The Devices tab: a row for each paired device, or what is missing.
#[kompozable]
pub fn DevicesTab(bottom: Dp) {
    let state = konrul_state();
    let title = string_resource(Res::string::tab_devices());
    LazyColumn(
        modifier = Modifier.fill_max_size(),
        content_padding = PaddingValues::new(0.dp(), 0.dp(), 0.dp(), bottom),
        content = move |this: &mut LazyListScope| {
            let t = title.clone();
            this.item(content = move || ListHeader(t.clone(), String::new(), 24.dp()));
            match state.clone() {
                KonrulState::Ready(list) if !list.is_empty() => {
                    let keys = list.clone();
                    this.items(
                        list.len() as i32,
                        key = Some(std::rc::Rc::new(move |i: i32| LazyKey::from(format!("d{}", keys[i as usize].id)))),
                        item_content = move |i: i32| DeviceRow(list[i as usize].clone()),
                    );
                }
                other => this.item(content = move || Said(other.clone())),
            }
        },
    );
}

/// What to tell where the rows would be: why Konrul can't give them (or that it has none, or is being asked).
#[kompozable]
fn Said(state: KonrulState) {
    let text = match state {
        KonrulState::Unknown => {
            Box(modifier = Modifier.fill_max_width().padding(32.dp()), content_alignment = Alignment::Center, content = || {
                IndeterminateCircularProgressIndicator();
            });
            return;
        }
        KonrulState::Ready(_) => string_resource(Res::string::konrul_no_devices()),
        KonrulState::Missing(Reason::NotInstalled) => string_resource(Res::string::konrul_missing()),
        KonrulState::Missing(Reason::NotAllowed) => string_resource(Res::string::konrul_not_allowed()),
        KonrulState::Missing(_) => string_resource(Res::string::konrul_not_ready()),
    };
    Text(
        text,
        style = MaterialTheme::typography().body_large,
        color = MaterialTheme::color_scheme().on_surface_variant,
        modifier = Modifier.padding_hv(24.dp(), 8.dp()),
    );
}

/// A device: its platform's icon, its name, and whether it is online; a tap opens its page.
#[kompozable]
fn DeviceRow(d: Device) {
    let colors = MaterialTheme::color_scheme();
    let status = string_resource(if d.online { Res::string::device_online() } else { Res::string::device_offline() });
    let icon = if d.platform == "android" { Icons::Outlined::Smartphone() } else { Icons::Outlined::Computer() };
    let id = d.id.clone();
    let name = d.name.clone();
    // (an offline device is dimmer, but still opens: its page says why there is nothing)
    let dim = if d.online { 1.0 } else { 0.6 };
    Row(
        modifier = Modifier.fill_max_width().clickable(on_click = move || push(Screen::Device(id.clone()))).padding_hv(16.dp(), 8.dp()),
        vertical_alignment = Alignment::CenterVertically,
        horizontal_arrangement = Arrangement::spaced_by(16.dp()),
        content = move || {
            let (icon, name, status) = (icon.clone(), name.clone(), status.clone());
            Box(
                modifier = Modifier.size(48.dp()).clip(CircleShape).background(colors.secondary_container),
                content_alignment = Alignment::Center,
                content = move || VectorIcon(icon.clone(), None, tint = colors.on_secondary_container),
            );
            Column(modifier = Modifier.weight(1.0).alpha(dim), content = move || {
                Text(name.clone(), max_lines = 1, overflow = TextOverflow::Ellipsis);
                Text(
                    status.clone(),
                    style = MaterialTheme::typography().body_medium,
                    color = colors.on_surface_variant,
                    max_lines = 1,
                );
            });
        },
    );
}

/// A device's page: for now its name under a back bar (its music comes with the next step).
#[kompozable]
pub fn DevicePage(id: String) {
    let name = match konrul_state() {
        KonrulState::Ready(list) => list.into_iter().find(|d| d.id == id).map(|d| d.name),
        _ => None,
    }
    .unwrap_or_default();
    Column(modifier = Modifier.fill_max_size().window_insets_padding(WindowInsets::status_bars()), content = move || {
        BackBar(name.clone(), None);
    });
}
