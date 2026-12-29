//! The settings screen (Sergi's look): the desktop's folders ([`crate::ui::folders`]); the theme (automatic, light,
//! dark), the system's colours and the UI's language (the system's, Turkish, English), kept at once; the devices
//! allowed or refused to control Tını, each with an × that takes it out (it is asked again); about the app: its
//! version (the repository's `VERSION`) with its updates' card ([`crate::updates`]), its licence and where its source is.

use crate::Res;
use crate::konrul::{KonrulState, konrul_state};
use crate::remote::trust;
use crate::settings::{self, Language, Theme};
use crate::ui::icons;
use crate::ui::shell::BackBar;
use crate::ui::tip::Tip;
use crate::updates;
use kompoz::prelude::*;
use std::rc::Rc;

/// The app's version, as `VERSION` at the repository's root says it.
pub const VERSION: &str = include_str!("../../../VERSION");

/// Where the source is (the link the source row opens).
const SOURCE: &str = "https://github.com/kasimtmc/Tini";

#[kompozable]
pub fn SettingsScreen() {
    let s = settings::get();
    let scroll = remember_scroll_state();
    Column(modifier = Modifier.fill_max_size(), content = move || {
        BackBar(string_resource(Res::string::settings()));
        let s = s.clone();
        Column(
            modifier = Modifier
                .fill_max_width()
                .weight(1.0)
                .vertical_scroll(&scroll)
                .window_insets_padding(WindowInsets::navigation_bars()),
            content = move || {
                if cfg!(not(target_os = "android")) {
                    crate::ui::folders::MyFolders(s.folders.clone());
                }
                Heading(string_resource(Res::string::settings_look()));
                Choice(
                    string_resource(Res::string::settings_theme()),
                    vec![
                        (string_resource(Res::string::settings_theme_auto()), s.theme == Theme::Auto),
                        (string_resource(Res::string::settings_theme_light()), s.theme == Theme::Light),
                        (string_resource(Res::string::settings_theme_dark()), s.theme == Theme::Dark),
                    ],
                    Rc::new(|i| settings::change(|s| s.theme = [Theme::Auto, Theme::Light, Theme::Dark][i])),
                );
                Toggle(
                    string_resource(Res::string::settings_system_colors()),
                    string_resource(Res::string::settings_system_colors_info()),
                    s.system_colors,
                    Rc::new(|v| settings::change(|s| s.system_colors = v)),
                );
                Toggle(
                    string_resource(Res::string::settings_spectrum_bar()),
                    string_resource(Res::string::settings_spectrum_bar_info()),
                    s.spectrum_bar,
                    Rc::new(|v| settings::change(|s| s.spectrum_bar = v)),
                );
                LanguageChoice(s.language);
                if !s.allowed.is_empty() || !s.refused.is_empty() {
                    ControllingDevices(s.allowed.clone(), s.refused.clone());
                }
                Heading(string_resource(Res::string::settings_about()));
                Updates(s.update_check);
                Item(
                    string_resource(Res::string::settings_licence()),
                    string_resource(Res::string::settings_licence_info()),
                    None,
                );
                let links = LocalUriHandler.current();
                Item(
                    string_resource(Res::string::settings_source()),
                    string_resource(Res::string::source_url()),
                    Some(Rc::new(move || links.open_uri(SOURCE))),
                );
                Spacer(modifier = Modifier.height(24.dp()));
            },
        );
    });
}

/// The updates' card (as Konrul's): "Tını <version>" over what the last check found, its button (Check, or Update
/// when a newer release is out: its page opened), and under it "check automatically".
#[kompozable]
fn Updates(auto: bool) {
    let status = updates::status();
    let scheme = MaterialTheme::color_scheme();
    Surface(
        modifier = Modifier.fill_max_width().padding_hv(16.dp(), 4.dp()),
        shape = std::sync::Arc::new(RoundedCornerShape(12.dp())),
        color = scheme.surface_container.copy(alpha = 0.6),
        border = Some(BorderStroke(1.dp(), scheme.outline_variant)),
        content = move || {
            let status = status.clone();
            Column(modifier = Modifier.fill_max_width(), content = move || {
                let status = status.clone();
                Row(
                    modifier = Modifier.fill_max_width().padding_sides(start = 16.dp(), end = 16.dp(), top = 12.dp(), bottom = 4.dp()),
                    vertical_alignment = Alignment::CenterVertically,
                    content = move || {
                        let line = match &status {
                            updates::Status::Idle => string_resource(Res::string::update_idle()),
                            updates::Status::Checking => string_resource(Res::string::update_checking()),
                            updates::Status::UpToDate => string_resource(Res::string::update_up_to_date()),
                            updates::Status::Available(v) => string_resource_formatted(Res::string::update_available(), &[v]),
                            updates::Status::Failed => string_resource(Res::string::update_failed()),
                        };
                        let title = string_resource_formatted(Res::string::update_version(), &[&updates::current()]);
                        Column(modifier = Modifier.weight(1.0).padding_sides(end = 16.dp()), content = move || {
                            Text(title.clone(), style = MaterialTheme::typography().title_small);
                            Text(line.clone(), style = MaterialTheme::typography().body_small, color = MaterialTheme::color_scheme().on_surface_variant);
                        });
                        let available = matches!(status, updates::Status::Available(_));
                        let links = LocalUriHandler.current();
                        OutlinedButton(
                            on_click = move || if available { links.open_uri(updates::RELEASE_PAGE) } else { updates::check(false) },
                            enabled = status != updates::Status::Checking,
                            content = move || {
                                Text(string_resource(if available { Res::string::update_get() } else { Res::string::update_check() }))
                            },
                        );
                    },
                );
                Toggle(
                    string_resource(Res::string::update_auto()),
                    String::new(),
                    auto,
                    Rc::new(|v| settings::change(|s| s.update_check = v)),
                );
            });
        },
    );
}

/// The devices allowed to control Tını, then the refused ones (said so), each with its ×.
#[kompozable]
fn ControllingDevices(allowed: Vec<String>, refused: Vec<String>) {
    Heading(string_resource(Res::string::controlling_devices()));
    let refused_text = string_resource(Res::string::refused_device());
    let rows = allowed.into_iter().map(|d| (d, None)).chain(refused.into_iter().map(|d| (d, Some(refused_text.clone()))));
    for (device, info) in rows {
        key(&device.clone(), move || ControllingDevice(device.clone(), info.clone()));
    }
}

/// A device's name as Konrul gives it (its id while it is unknown), what it is (refused), its ×.
#[kompozable]
fn ControllingDevice(device: String, info: Option<String>) {
    let name = match konrul_state() {
        KonrulState::Ready(list) => list.into_iter().find(|d| d.id == device && !d.name.is_empty()).map(|d| d.name),
        _ => None,
    }
    .unwrap_or_else(|| device.clone());
    Row(
        modifier = Modifier.fill_max_width().padding_sides(start = 16.dp(), end = 4.dp(), top = 4.dp(), bottom = 4.dp()),
        vertical_alignment = Alignment::CenterVertically,
        content = move || {
            let (name, info) = (name.clone(), info.clone());
            Column(modifier = Modifier.weight(1.0).padding_sides(end = 8.dp()), content = move || {
                Text(name.clone(), style = MaterialTheme::typography().body_large);
                if let Some(info) = info.clone() {
                    Text(info, style = MaterialTheme::typography().body_medium, color = MaterialTheme::color_scheme().on_surface_variant);
                }
            });
            let (device, remove) = (device.clone(), string_resource(Res::string::remove_device()));
            Tip(remove.clone(), move || {
                let (device, remove) = (device.clone(), remove.clone());
                IconButton(
                    on_click = move || trust::forget(&device),
                    content = move || VectorIcon(icons::close(), Some(remove.clone())),
                );
            });
        },
    );
}

/// A group's heading.
#[kompozable]
fn Heading(text: String) {
    Text(
        text,
        color = MaterialTheme::color_scheme().primary,
        style = MaterialTheme::typography().title_small,
        modifier = Modifier.padding_sides(start = 16.dp(), end = 16.dp(), top = 24.dp(), bottom = 8.dp()),
    );
}

/// A title over a line of what it is.
#[kompozable]
fn Words(title: String, info: String) {
    Text(title, style = MaterialTheme::typography().body_large);
    if info.is_empty() {
        return;
    }
    Text(info, style = MaterialTheme::typography().body_medium, color = MaterialTheme::color_scheme().on_surface_variant);
}

/// A row; tapped, `on_click` (none: only told).
#[kompozable]
fn Item(title: String, info: String, on_click: Option<Rc<dyn Fn()>>) {
    let mut m = Modifier.fill_max_width();
    if let Some(f) = on_click {
        m = m.clickable(on_click = move || f());
    }
    Column(modifier = m.padding_hv(16.dp(), 12.dp()), content = move || Words(title.clone(), info.clone()));
}

/// A row with a switch.
#[kompozable]
fn Toggle(title: String, info: String, on: bool, set: Rc<dyn Fn(bool)>) {
    let tapped = set.clone();
    Row(
        modifier = Modifier.fill_max_width().clickable(on_click = move || tapped(!on)).padding_hv(16.dp(), 12.dp()),
        vertical_alignment = Alignment::CenterVertically,
        content = move || {
            let (title, info) = (title.clone(), info.clone());
            Column(modifier = Modifier.weight(1.0).padding_sides(end = 16.dp()), content = move || Words(title.clone(), info.clone()));
            Switch(on, Some(set.clone()));
        },
    );
}

/// The UI's language: the system's, or Turkish or English (each named in its own language, whatever the UI's). A
/// wide window: the title and the chips in a row; a narrow one: the chips under the title, wrapping.
#[kompozable]
fn LanguageChoice(now: Language) {
    let values = vec![
        (string_resource(Res::string::language_system()), now == Language::System),
        ("Türkçe".to_string(), now == Language::Turkish),
        ("English".to_string(), now == Language::English),
    ];
    let pick: Rc<dyn Fn(usize)> =
        Rc::new(|i| settings::change(|s| s.language = [Language::System, Language::Turkish, Language::English][i]));
    let title = string_resource(Res::string::language());
    if crate::ui::shell::window_width_dp() < crate::ui::shell::WIDE_FROM_DP {
        Choice(title, values, pick);
        return;
    }
    Row(
        modifier = Modifier.fill_max_width().padding_hv(16.dp(), 12.dp()),
        vertical_alignment = Alignment::CenterVertically,
        horizontal_arrangement = Arrangement::spaced_by(8.dp()),
        content = move || {
            Text(title.clone(), style = MaterialTheme::typography().body_large, modifier = Modifier.weight(1.0));
            Chips(values.clone(), pick.clone());
        },
    );
}

/// A setting with a few values: its title, the values as chips (`pick` gets the tapped one's place).
#[kompozable]
fn Choice(title: String, values: Vec<(String, bool)>, pick: Rc<dyn Fn(usize)>) {
    Column(modifier = Modifier.fill_max_width().padding_hv(16.dp(), 12.dp()), content = move || {
        Text(title.clone(), style = MaterialTheme::typography().body_large);
        let (values, pick) = (values.clone(), pick.clone());
        FlowRow(
            modifier = Modifier.padding_sides(top = 8.dp()),
            horizontal_arrangement = Arrangement::spaced_by(8.dp()),
            content = move || Chips(values.clone(), pick.clone()),
        );
    });
}

/// The values as chips, the picked one selected (`pick` gets the tapped one's place).
#[kompozable]
fn Chips(values: Vec<(String, bool)>, pick: Rc<dyn Fn(usize)>) {
    for (i, (name, on)) in values.into_iter().enumerate() {
        let pick = pick.clone();
        FilterChip(selected = on, on_click = move || pick(i), label = move || Text(name.clone()));
    }
}
