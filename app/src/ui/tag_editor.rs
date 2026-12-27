//! The page editing a track's tags (all its fields) or an album's (the fields its tracks share), on the frosted
//! glass: the cover at the top (a tap: choose another, or remove it), the fields stacked, the numbers side by side.
//! Save writes only what changed and goes back; Back discards. A field the tracks disagree on shows "Different
//! values" and stays untouched unless typed in; a number or a year that isn't one keeps Save disabled.

use crate::Res;
use crate::tags::{self, Edit, Fields, Opened, TagsMessage};
use crate::ui::glass::{OVERLAY_TINT, glass, menu_shape, overlay_glass};
use crate::ui::icons;
use crate::ui::lists::{BIG_COVER_PX, Cover};
use crate::ui::shell::{BackBar, Message, Screen, messages_told, notify, pop, push};
use kompoz::prelude::*;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

/// What the editor showing has: its tracks' files being read, or what they opened.
#[derive(Clone, Debug, PartialEq)]
enum Editing {
    Reading(Vec<i64>),
    Ready(Opened),
}

/// What the editor showing has (app state: kept while the activity is made again).
fn opened_state() -> &'static MutableState<Option<Editing>> {
    static STATE: OnceLock<MutableState<Option<Editing>>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(None))
}

/// The editors opened so far: a reading's answer is taken only by the editor it was for (the latest).
static OPENS: AtomicU64 = AtomicU64::new(0);

/// Opens the editor of the tracks `ids` (one: a track's; several: an album's): shown at once while their files are
/// read on a worker, then with their fields. Tracks that can't be opened aren't: the page goes back and the user is
/// told (once).
pub fn open_editor(ids: Vec<i64>) {
    let told = messages_told();
    let open = OPENS.fetch_add(1, Ordering::SeqCst) + 1;
    opened_state().set(Some(Editing::Reading(ids.clone())));
    push(Screen::TagEditor(ids.clone()));
    tags::open_in_background(ids, move |opened| {
        if OPENS.load(Ordering::SeqCst) != open {
            return;
        }
        match opened {
            Some(opened) => opened_state().set(Some(Editing::Ready(opened))),
            None => {
                // (the page goes back on its own once it has nothing)
                opened_state().set(None);
                if messages_told() == told {
                    notify(Message::Tags(TagsMessage::Failed));
                }
            }
        }
    });
}

/// A year field's text: trimmed, empty = none, one to four digits = the year (0 refused, as a track number's is),
/// anything else refused.
pub fn parse_year(text: &str) -> Result<Option<i32>, ()> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    if text.len() > 4 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(());
    }
    match text.parse::<i32>() {
        Ok(0) | Err(_) => Err(()),
        Ok(year) => Ok(Some(year)),
    }
}

/// A text field's change from `old` (`None`: the tracks differ, untouched unless typed in).
fn text_change(old: &Option<Option<String>>, typed: &str) -> Option<Option<String>> {
    match old {
        Some(old) => tags::text_edit(old, typed),
        None => {
            let typed = typed.trim();
            (!typed.is_empty()).then(|| Some(typed.to_string()))
        }
    }
}

/// A track or disc number field's change from `old`; refused if it isn't a number.
fn number_change(old: Option<u32>, typed: &str) -> Result<Option<Option<u32>>, ()> {
    let v = tags::parse_number(typed)?;
    Ok((v != old).then_some(v))
}

/// A year field's change from `old` (`None`: the tracks differ); refused if it isn't a year.
fn year_change(old: &Option<Option<i32>>, typed: &str) -> Result<Option<Option<i32>>, ()> {
    let v = parse_year(typed)?;
    Ok(match old {
        Some(old) => (v != *old).then_some(v),
        None => v.map(Some),
    })
}

/// The values the editor starts from: a track's own, or (`None` where they differ) what an album's tracks share.
#[derive(Clone)]
struct Start {
    title: Option<Option<String>>,
    artist: Option<Option<String>>,
    album: Option<Option<String>>,
    album_artist: Option<Option<String>>,
    genre: Option<Option<String>>,
    year: Option<Option<i32>>,
    track: Option<u32>,
    track_total: Option<u32>,
    disc: Option<u32>,
    disc_total: Option<u32>,
}

impl Start {
    fn of(fields: &[Fields]) -> Start {
        match fields {
            [one] => Start {
                title: Some(one.title.clone()),
                artist: Some(one.artist.clone()),
                album: Some(one.album.clone()),
                album_artist: Some(one.album_artist.clone()),
                genre: Some(one.genre.clone()),
                year: Some(one.year),
                track: one.track,
                track_total: one.track_total,
                disc: one.disc,
                disc_total: one.disc_total,
            },
            all => {
                let s = tags::shared(all);
                Start {
                    title: None,
                    artist: None,
                    album: s.album,
                    album_artist: s.album_artist,
                    genre: s.genre,
                    year: s.year,
                    track: None,
                    track_total: None,
                    disc: None,
                    disc_total: None,
                }
            }
        }
    }
}

fn text_of(v: &Option<Option<String>>) -> String {
    v.clone().flatten().unwrap_or_default()
}

fn number_text<T: ToString>(v: Option<T>) -> String {
    v.map(|n| n.to_string()).unwrap_or_default()
}

/// The fields' states, in the page's order.
#[derive(Clone)]
struct Typed {
    title: TextFieldState,
    artist: TextFieldState,
    album: TextFieldState,
    album_artist: TextFieldState,
    track: TextFieldState,
    track_total: TextFieldState,
    disc: TextFieldState,
    disc_total: TextFieldState,
    year: TextFieldState,
    genre: TextFieldState,
}

/// The edit the fields make (only what changed; an album's: its shared fields only), or refused while a number
/// or the year isn't one. `cover`: the cover's change.
fn edit_of(start: &Start, typed: &Typed, album: bool, cover: Option<Option<Vec<u8>>>) -> Result<Edit, ()> {
    let mut edit = Edit {
        album: text_change(&start.album, &typed.album.text()),
        album_artist: text_change(&start.album_artist, &typed.album_artist.text()),
        genre: text_change(&start.genre, &typed.genre.text()),
        year: year_change(&start.year, &typed.year.text())?,
        cover,
        ..Edit::default()
    };
    if !album {
        edit.title = text_change(&start.title, &typed.title.text());
        edit.artist = text_change(&start.artist, &typed.artist.text());
        edit.track = number_change(start.track, &typed.track.text())?;
        edit.track_total = number_change(start.track_total, &typed.track_total.text())?;
        edit.disc = number_change(start.disc, &typed.disc.text())?;
        edit.disc_total = number_change(start.disc_total, &typed.disc_total.text())?;
    }
    Ok(edit)
}

/// The editor of the tracks `ids` (one: all its fields; several: an album's); a progress ring while their files
/// are read. Shown without what it opened (the app ended meanwhile, or the files couldn't be opened), it goes back.
#[kompozable]
pub fn TagEditor(ids: Rc<Vec<i64>>) {
    let album = ids.len() > 1;
    let title = string_resource(if album { Res::string::edit_album() } else { Res::string::edit_info() });
    let opened = match opened_state().get() {
        Some(Editing::Ready(o)) if o.ids == *ids => o,
        Some(Editing::Reading(r)) if r == *ids => {
            Column(modifier = Modifier.fill_max_size(), content = move || {
                BackBar(title.clone());
                Box(
                    modifier = Modifier.fill_max_width().padding(32.dp()).test_tag("tag_loading"),
                    content_alignment = Alignment::Center,
                    content = || IndeterminateCircularProgressIndicator(),
                );
            });
            return;
        }
        _ => {
            // (back to where it came from, from an effect and not in the composition)
            LaunchedEffect(format!("{ids:?}"), async move {
                pop();
            });
            Column(modifier = Modifier.fill_max_size(), content = || BackBar(String::new()));
            return;
        }
    };
    let start = Start::of(&opened.fields);
    let typed = Typed {
        title: remember_text_field_state(initial_text = text_of(&start.title)),
        artist: remember_text_field_state(initial_text = text_of(&start.artist)),
        album: remember_text_field_state(initial_text = text_of(&start.album)),
        album_artist: remember_text_field_state(initial_text = text_of(&start.album_artist)),
        track: remember_text_field_state(initial_text = number_text(start.track)),
        track_total: remember_text_field_state(initial_text = number_text(start.track_total)),
        disc: remember_text_field_state(initial_text = number_text(start.disc)),
        disc_total: remember_text_field_state(initial_text = number_text(start.disc_total)),
        year: remember_text_field_state(initial_text = number_text(start.year.flatten())),
        genre: remember_text_field_state(initial_text = text_of(&start.genre)),
    };
    // (the cover removed; a picked one is the tags' own state)
    let removed = remember(|| mutable_state_of(false));
    let picked = tags::picked_cover();
    let cover_edit = if removed.get() {
        Some(None)
    } else {
        picked.clone().map(Some)
    };
    let edit = edit_of(&start, &typed, album, cover_edit);
    let scroll = remember_scroll_state();
    Column(modifier = Modifier.fill_max_size(), content = move || {
        let (edit, ids) = (edit.clone(), ids.clone());
        let save: Rc<dyn Fn()> = Rc::new(move || {
            let (edit, ids) = (edit.clone(), ids.clone());
            TextButton(
                modifier = Modifier.test_tag("tag_save"),
                enabled = edit.is_ok(),
                on_click = move || {
                    let Ok(edit) = edit.clone() else { return };
                    if edit != Edit::default() {
                        tags::save(&ids, edit);
                    }
                    pop();
                },
                content = || Text(string_resource(Res::string::save())),
            );
        });
        BackBar(title.clone(), actions = Some(save));
        let (opened, start, typed, removed, picked) =
            (opened.clone(), start.clone(), typed.clone(), removed.clone(), picked.clone());
        // (the keyboard's room taken by a box around the scrolling, so the part that scrolls ends above it and a
        // field focused is brought into view there; the navigation bar's inside, the fields scrolling behind it:
        // with the keyboard up that room is already taken, not added again)
        let scroll = scroll.clone();
        Box(modifier = Modifier.fill_max_width().weight(1.0).ime_padding(), content = move || {
            let (opened, start, typed, removed, picked) =
                (opened.clone(), start.clone(), typed.clone(), removed.clone(), picked.clone());
            Column(
                modifier = Modifier
                    .fill_max_size()
                    .test_tag("tag_editor_scroll")
                    .vertical_scroll(&scroll)
                    .window_insets_padding(WindowInsets::navigation_bars())
                    .padding_sides(start = 16.dp(), end = 16.dp(), bottom = 16.dp()),
                horizontal_alignment = Alignment::CenterHorizontally,
                content = move || {
                    let (opened, start, typed, removed, picked) =
                        (opened.clone(), start.clone(), typed.clone(), removed.clone(), picked.clone());
                    Column(
                        modifier = glass(
                            Modifier.test_tag("tag_editor_glass").width_in(max = 560.dp()).fill_max_width(),
                            RoundedCornerShape(28.dp()),
                            OVERLAY_TINT,
                        )
                        .padding(20.dp()),
                        horizontal_alignment = Alignment::CenterHorizontally,
                        vertical_arrangement = Arrangement::spaced_by(12.dp()),
                        content = move || {
                            EditorCover(opened.clone(), removed.clone(), picked.clone(), album);
                            let differ = string_resource(Res::string::different_values());
                            if !album {
                                Field(typed.title.clone(), Res::string::title(), "tag_title", false, None, false);
                                Field(typed.artist.clone(), Res::string::artist(), "tag_artist", false, None, false);
                            }
                            let placeholder = |old: bool| (!old).then(|| differ.clone());
                            Field(typed.album.clone(), Res::string::album(), "tag_album", false, placeholder(start.album.is_some()), false);
                            Field(
                                typed.album_artist.clone(),
                                Res::string::album_artist(),
                                "tag_album_artist",
                                false,
                                placeholder(start.album_artist.is_some()),
                                false,
                            );
                            if !album {
                                NumberPair(typed.track.clone(), typed.track_total.clone(), Res::string::track_no(), "tag_track", "tag_track_total");
                                NumberPair(typed.disc.clone(), typed.disc_total.clone(), Res::string::disc_no(), "tag_disc", "tag_disc_total");
                            }
                            let year_bad = parse_year(&typed.year.text()).is_err();
                            Field(typed.year.clone(), Res::string::year(), "tag_year", true, placeholder(start.year.is_some()), year_bad);
                            Field(typed.genre.clone(), Res::string::genre(), "tag_genre", false, placeholder(start.genre.is_some()), false);
                        },
                    );
                },
            );
        });
    });
}

/// The cover at the editor's top: the one picked, else the file's own (the first track's), else the album's
/// cached one; a music note once removed. A tap opens its menu (choose another, remove it).
#[kompozable]
fn EditorCover(opened: Opened, removed: MutableState<bool>, picked: Option<Vec<u8>>, album: bool) {
    let colors = MaterialTheme::color_scheme();
    let menu = remember(|| mutable_state_of(false));
    let shown: Option<Vec<u8>> = if removed.get() { None } else { picked.clone().or(opened.cover.clone()) };
    // (the album's cached cover, where the file has none: of the first track)
    let cached = if removed.get() || shown.is_some() {
        None
    } else {
        opened.ids.first().and_then(|id| crate::library::library().get(*id).map(|t| (t.album_id, t.uri.clone())))
    };
    let can_remove = !removed.get() && (picked.is_some() || opened.cover.is_some() || album);
    let opener = menu.clone();
    let picker_window = crate::ui::folders::remember_picker_window();
    Box(content = move || {
        let (shown, cached, opener) = (shown.clone(), cached.clone(), opener.clone());
        let picker_window = picker_window.clone();
        Box(
            modifier = Modifier
                .size(200.dp())
                .clip(RoundedCornerShape(16.dp()))
                .background(colors.surface_container_high)
                .test_tag("tag_cover")
                .clickable(on_click = move || opener.set(true)),
            content_alignment = Alignment::Center,
            content = move || match (shown.clone(), cached.clone()) {
                (Some(bytes), _) => AsyncImage(bytes, None, modifier = Modifier.fill_max_size(), content_scale = ContentScale::Crop),
                (None, Some((album_id, uri))) => Cover(album_id, uri, BIG_COVER_PX, Modifier.fill_max_size(), 0.dp()),
                (None, None) => VectorIcon(icons::music_note(), None, tint = colors.on_surface_variant),
            },
        );
        let (shut, removed) = (menu.clone(), removed.clone());
        DropdownMenu(
            container_color = Color::Transparent, shadow_elevation = 0.dp(), tonal_elevation = 0.dp(), modifier = overlay_glass(Modifier, menu_shape()), shape = Arc::new(menu_shape()),
            expanded = menu.get(), on_dismiss_request = move || shut.set(false), content = move || {
            let (a, b, ra, rb) = (menu.clone(), menu.clone(), removed.clone(), removed.clone());
            let picker_window = picker_window.clone();
            DropdownMenuItem(
                text = || Text(string_resource(Res::string::choose_cover())),
                on_click = move || {
                    a.set(false);
                    ra.set(false);
                    picker_window();
                    tags::choose_cover();
                },
            );
            if can_remove {
                DropdownMenuItem(
                    text = || Text(string_resource(Res::string::remove_cover())),
                    on_click = move || {
                        b.set(false);
                        rb.set(true);
                    },
                );
            }
        });
    });
}

/// A field: its label above its text, `placeholder` while empty, refused (`bad`) in the error colors; `number`: a
/// number keyboard.
#[kompozable]
fn Field(state: TextFieldState, label: StringResource, tag: &'static str, number: bool, placeholder: Option<String>, bad: bool) {
    OutlinedTextField(
        state,
        modifier = Modifier.fill_max_width().test_tag(tag),
        label = Some(Rc::new(move |_: &dyn TextFieldLabelScope| Text(string_resource(label.clone()))) as TextFieldLabel),
        label_position = TextFieldLabelPosition::cutout(true, Alignment::Start, Alignment::Start),
        placeholder = placeholder.map(|p| Rc::new(move || Text(p.clone())) as TextFieldSlot),
        is_error = bad,
        keyboard_options = keyboard(number),
        line_limits = TextFieldLineLimits::SingleLine,
    );
}

fn keyboard(number: bool) -> KeyboardOptions {
    if number { KeyboardOptions { keyboard_type: KeyboardType::Number, ..KeyboardOptions::Default } } else { KeyboardOptions::Default }
}

/// A number and its total side by side ("3 of 12"), each refused in the error colors while it isn't a number.
#[kompozable]
fn NumberPair(number: TextFieldState, total: TextFieldState, label: StringResource, tag: &'static str, total_tag: &'static str) {
    Row(
        modifier = Modifier.fill_max_width(),
        vertical_alignment = Alignment::CenterVertically,
        horizontal_arrangement = Arrangement::spaced_by(12.dp()),
        content = move || {
            let (number, total, label) = (number.clone(), total.clone(), label.clone());
            let (n_bad, t_bad) = (tags::parse_number(&number.text()).is_err(), tags::parse_number(&total.text()).is_err());
            Box(modifier = Modifier.weight(1.0), content = move || {
                Field(number.clone(), label.clone(), tag, true, None, n_bad);
            });
            Text(string_resource(Res::string::of_total()), modifier = Modifier.padding_sides(top = 8.dp()));
            Box(modifier = Modifier.weight(1.0), content = move || {
                OutlinedTextField(
                    total.clone(),
                    modifier = Modifier.fill_max_width().test_tag(total_tag),
                    is_error = t_bad,
                    keyboard_options = keyboard(true),
                    line_limits = TextFieldLineLimits::SingleLine,
                );
            });
        },
    );
}
