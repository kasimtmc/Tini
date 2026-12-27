//! The search screen: a query, and what in the library matches it, under a heading each: artists, albums, tracks (a
//! group with nothing in it hidden). The rows are the lists' own, and a tap does what it does there.
//!
//! The library is searched a moment after the typing stops, on a worker (the search keys are folded once per read
//! of the library, not per keystroke). The query and its results are the app's (states outside the composition):
//! back from an artist's page, the search is as it was.

use crate::Res;
use crate::library::{library, status};
use crate::ui::icons;
use crate::ui::tip::Tip;
use crate::ui::lists::{AlbumRow, ArtistRow, TrackRow, known_bad, tap_track};
use crate::ui::shell::{Screen, pop, push};
use kompoz::prelude::*;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use tini_library::SearchResult;

/// How long a keystroke waits for the next before the library is searched.
const DEBOUNCE_MS: u64 = 200;

/// What a query found.
#[derive(Debug, Default, PartialEq)]
struct Found {
    query: String,
    result: SearchResult,
}

fn query_state() -> &'static MutableState<String> {
    static STATE: OnceLock<MutableState<String>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(String::new()))
}

/// The last query's results (none for an empty query).
fn found_state() -> &'static MutableState<Option<Arc<Found>>> {
    static STATE: OnceLock<MutableState<Option<Arc<Found>>>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(None))
}

/// Opens the search, its query empty.
pub fn open() {
    query_state().set(String::new());
    found_state().set(None);
    push(Screen::Search);
}

#[kompozable]
pub fn SearchScreen() {
    let field = remember_text_field_state(initial_text = query_state().peek());
    let text = field.text();
    let revision = status().revision;
    // (searched a moment after the typing stops, and again when the library is read again)
    LaunchedEffect((text.clone(), revision), async move {
        query_state().set(text.clone());
        let q = text.trim().to_string();
        if q.is_empty() {
            found_state().set(None);
            return;
        }
        delay_ms(DEBOUNCE_MS).await;
        let lib = library();
        let result = with_context_background(Dispatchers::Default, move || async move { lib.search(&q) }).await;
        found_state().set(Some(Arc::new(Found { query: text, result })));
    });
    let focus = remember(FocusRequester::new);
    let f = focus.clone();
    LaunchedEffect((), async move {
        f.request_focus();
    });
    let found = found_state().get();
    Column(modifier = Modifier.fill_max_size(), content = move || {
        SearchBar(field.clone(), focus.clone());
        let Some(found) = found.clone() else { return };
        let r = &found.result;
        if r.artists.is_empty() && r.albums.is_empty() && r.tracks.is_empty() {
            Box(
                modifier = Modifier.fill_max_width().padding(32.dp()),
                content_alignment = Alignment::Center,
                content = || {
                    Text(
                        string_resource(Res::string::search_nothing()),
                        color = MaterialTheme::color_scheme().on_surface_variant,
                    )
                },
            );
            return;
        }
        Results(found);
    });
}

/// Back, and the query.
#[kompozable]
fn SearchBar(field: TextFieldState, focus: FocusRequester) {
    Row(
        modifier = Modifier.fill_max_width().window_insets_padding(WindowInsets::status_bars()).padding_hv(4.dp(), 8.dp()),
        vertical_alignment = Alignment::CenterVertically,
        content = move || {
            let back = string_resource(Res::string::back());
            Tip(back.clone(), move || {
                let back = back.clone();
                IconButton(
                    on_click = || {
                        pop();
                    },
                    content = move || VectorIcon(icons::arrow_left(), Some(back.clone())),
                );
            });
            TextField(
                field.clone(),
                modifier = Modifier.weight(1.0).padding_sides(end = 12.dp()).test_tag("search_field").focus_requester(&focus),
                placeholder = Some(Rc::new(|| Text(string_resource(Res::string::search_hint()))) as Rc<dyn Fn()>),
                leading_icon = Some(Rc::new(|| VectorIcon(icons::search(), None)) as Rc<dyn Fn()>),
                line_limits = TextFieldLineLimits::SingleLine,
                shape = Arc::new(RoundedCornerShape(28.dp())),
                colors = TextFieldDefaults.colors(
                    focused_indicator_color = Color::Transparent,
                    unfocused_indicator_color = Color::Transparent
                ),
            );
        },
    );
}

/// A group's heading.
#[kompozable]
fn Heading(title: String, tag: &'static str) {
    Text(
        title,
        color = MaterialTheme::color_scheme().primary,
        style = MaterialTheme::typography().title_small,
        modifier = Modifier.test_tag(tag).padding_sides(start = 16.dp(), end = 16.dp(), top = 16.dp(), bottom = 4.dp()),
    );
}

/// The groups with something in them, each under its heading.
#[kompozable]
fn Results(found: Arc<Found>) {
    let bad = known_bad();
    let lib = library();
    // (each query its own list: a new one starts at its top)
    let q = found.query.clone();
    key(&q, move || {
        let (found, bad, lib) = (found.clone(), bad.clone(), lib.clone());
        let state = remember_lazy_list_state();
        LazyColumn(
            modifier = Modifier.fill_max_size(),
            state = Some(state),
            content_padding = PaddingValues::new(0.dp(), 0.dp(), 0.dp(), 16.dp()),
            content = move |this: &mut LazyListScope| {
                let r = &found.result;
                if !r.artists.is_empty() {
                    this.item(
                        key = Some(LazyKey::from("h-artists".to_string())),
                        content = || Heading(string_resource(Res::string::tab_artists()), "search_artists"),
                    );
                    let (keys, rows) = (found.clone(), found.clone());
                    this.items(
                        r.artists.len() as i32,
                        key = Some(Rc::new(move |i: i32| LazyKey::from(format!("a{:?}", keys.result.artists[i as usize].name)))),
                        item_content = move |i: i32| ArtistRow(rows.result.artists[i as usize].clone(), None),
                    );
                }
                if !r.albums.is_empty() {
                    this.item(
                        key = Some(LazyKey::from("h-albums".to_string())),
                        content = || Heading(string_resource(Res::string::tab_albums()), "search_albums"),
                    );
                    let (keys, rows) = (found.clone(), found.clone());
                    this.items(
                        r.albums.len() as i32,
                        key = Some(Rc::new(move |i: i32| LazyKey::from(format!("l{}", keys.result.albums[i as usize].id)))),
                        item_content = move |i: i32| AlbumRow(rows.result.albums[i as usize].clone()),
                    );
                }
                if !r.tracks.is_empty() {
                    this.item(
                        key = Some(LazyKey::from("h-tracks".to_string())),
                        content = || Heading(string_resource(Res::string::tab_tracks()), "search_tracks"),
                    );
                    let ids = Rc::new(r.tracks.clone());
                    let (keys, bad, lib) = (ids.clone(), bad.clone(), lib.clone());
                    this.items(
                        ids.len() as i32,
                        key = Some(Rc::new(move |i: i32| LazyKey::from(format!("t{}", keys[i as usize])))),
                        item_content = move |i: i32| {
                            let Some(t) = lib.get(ids[i as usize]).cloned() else { return };
                            // (a tap plays the tracks found from this one, as a list does)
                            let (ids, b) = (ids.clone(), bad.clone());
                            let click: Rc<dyn Fn()> = Rc::new(move || tap_track(&crate::library::local_catalog(), &ids, i as usize, &b));
                            TrackRow(t, bad.clone(), None, click);
                        },
                    );
                }
            },
        );
    });
}
