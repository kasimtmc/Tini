//! The screens and how they lead to one another: the tabs (artists, albums, tracks, folders, devices) in a pill
//! floating over the bottom (the desktop's at every width; a phone's or a tablet's a rail at the side of a wide
//! window, 600 dp and more); an artist's, an album's or a
//! folder's page over them (a device's page, and its artists' and albums'); back goes back. Search, settings, Now playing and the queue are pushed the same way.
//!
//! The stack and the tab are the app's (states outside the composition): a page pushed stays while the activity is
//! made again, and anything can [`push`] or [`pop`]. Short messages (a format not supported yet, a track skipped)
//! show as a snackbar ([`notify`]).

use crate::Res;
use crate::library::local_catalog;
use crate::player::{Notice, player};
use crate::ui::glass::glass;
use crate::ui::icons;
use crate::ui::tip::Tip;
use crate::ui::lists::{AlbumGrid, ArtistList, FolderList, TrackList};
use crate::ui::mini_player::{MINI_PLAYER_HEIGHT_DP, MiniPlayer};
use kompoz::prelude::*;
use std::rc::Rc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

/// The home screen's tabs, in the bar's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Artists,
    Albums,
    Tracks,
    Folders,
    /// The saved playlists (M3U files).
    Playlists,
    /// The devices Konrul has paired.
    Devices,
}

pub const TABS: [Tab; 6] = [Tab::Artists, Tab::Albums, Tab::Tracks, Tab::Folders, Tab::Playlists, Tab::Devices];

impl Tab {
    /// Its icon (the same selected or not: the selection shows in its color).
    pub fn icon(self) -> ImageVector {
        match self {
            Tab::Artists => icons::user(),
            Tab::Albums => icons::vinyl(),
            Tab::Tracks => icons::music_note(),
            Tab::Folders => icons::folder(),
            Tab::Playlists => icons::playlist(),
            Tab::Devices => icons::devices(),
        }
    }

}

#[kompozable]
pub fn tab_name(tab: Tab) -> String {
    string_resource(match tab {
        Tab::Artists => Res::string::tab_artists(),
        Tab::Albums => Res::string::tab_albums(),
        Tab::Tracks => Res::string::tab_tracks(),
        Tab::Folders => Res::string::tab_folders(),
        Tab::Playlists => Res::string::tab_playlists(),
        Tab::Devices => Res::string::tab_devices(),
    })
}

/// What shows: the tabs, or a page over them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Screen {
    Tabs,
    /// An artist's tracks (`None`: the unknown artist's).
    Artist(Option<String>),
    Album(i64),
    Folder(String),
    /// A saved playlist's page (by the list's id).
    Playlist(String),
    /// A paired device's page (by its Konrul id).
    Device(String),
    /// An artist of a device's music (the device's id; `None`: the unknown artist).
    DeviceArtist(String, Option<String>),
    /// An album of a device's music (the device's id, the album's negative id).
    DeviceAlbum(String, i64),
    Search,
    Settings,
    NowPlaying,
    Queue,
    /// The tag editor of these tracks (one: a track's; several: an album's).
    TagEditor(Vec<i64>),
}

fn stack() -> &'static MutableState<Vec<Screen>> {
    static STATE: OnceLock<MutableState<Vec<Screen>>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(Vec::new()))
}

fn tab_state() -> &'static MutableState<Tab> {
    static STATE: OnceLock<MutableState<Tab>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(Tab::Artists))
}

/// Shows `s` over what shows now.
pub fn push(s: Screen) {
    let st = stack();
    let mut v = st.peek();
    if s == Screen::Tabs {
        v.clear();
    } else if v.last() != Some(&s) {
        v.push(s);
    }
    st.set(v);
}

/// Goes back one screen; false if the tabs showed already.
pub fn pop() -> bool {
    let st = stack();
    let mut v = st.peek();
    let popped = v.pop().is_some();
    if popped {
        st.set(v);
    }
    popped
}

/// What shows now (a state).
pub fn top() -> Screen {
    stack().get().last().cloned().unwrap_or(Screen::Tabs)
}

/// The home screen's tab (a state).
pub fn tab() -> Tab {
    tab_state().get()
}

/// Picks a tab.
pub fn set_tab(t: Tab) {
    tab_state().set(t);
}

// ---- messages ----

/// A short message for the user (its text is the strings', made where it shows).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// A format Tını can't play yet: its label (`None`: a format it doesn't know).
    NotSupported(Option<&'static str>),
    /// A track that failed was skipped.
    Skipped(String),
    /// A download finished into Music/Tını.
    Downloaded,
    /// A download finished, but in Konrul's own download folder (it can't write elsewhere).
    SavedInKonrul,
    /// A send finished: the device's name.
    Sent(String),
    /// A transfer failed; Konrul's error text.
    TransferFailed(String),
    /// A playlist edit was refused.
    Playlist(crate::playlists::Refusal),
    /// Tracks were added to the playlist of this name.
    AddedTo(String),
    /// A tags edit was refused or failed.
    Tags(crate::tags::TagsMessage),
    /// The music couldn't go to another device's Tını.
    Remote(crate::remote::controller::Notice),
}

/// The message to show, numbered (the same message twice shows twice); none once it has shown.
fn message_state() -> &'static MutableState<Option<(u64, Message)>> {
    static STATE: OnceLock<MutableState<Option<(u64, Message)>>> = OnceLock::new();
    STATE.get_or_init(|| mutable_state_of(None))
}

/// The next message's number (from 1).
static NEXT_MESSAGE: AtomicU64 = AtomicU64::new(1);
/// The last message shown (or showing): a shell made again doesn't show it again.
static SHOWN_MESSAGE: AtomicU64 = AtomicU64::new(0);

/// How many messages were asked for so far (a test's).
#[doc(hidden)]
pub fn messages_told() -> u64 {
    NEXT_MESSAGE.load(Ordering::Relaxed) - 1
}

/// The message waiting to show (a test's).
#[doc(hidden)]
pub fn waiting_message() -> Option<Message> {
    message_state().peek().map(|(_, m)| m)
}

/// Shows `m` as a snackbar (in place of one showing).
pub fn notify(m: Message) {
    let n = NEXT_MESSAGE.fetch_add(1, Ordering::Relaxed);
    message_state().set(Some((n, m)));
}

/// What the player has to tell, as messages (after something was asked of it, and as it moves on).
pub fn drain_notices() {
    while let Some(n) = player().take_notice() {
        notify(match n {
            Notice::SkippedUnplayable { title } => Message::Skipped(title),
            Notice::NotSupportedYet { format } => {
                // (a format the player doesn't know is the strings' "unknown format", not its own word for it)
                let known = format != tini_library::Format::Other.label();
                Message::NotSupported(known.then_some(format))
            }
        });
    }
}

/// The text of `m`, in the user's language.
#[kompozable]
fn message_text(m: Message) -> String {
    match m {
        Message::NotSupported(label) => crate::ui::lists::not_supported_text(label),
        Message::Skipped(title) => string_resource_formatted(Res::string::skipped_unplayable(), &[&title]),
        Message::Downloaded => string_resource(Res::string::downloaded()),
        Message::Sent(device) => string_resource_formatted(Res::string::sent(), &[&device]),
        Message::SavedInKonrul => string_resource(Res::string::saved_in_konrul()),
        Message::TransferFailed(why) if why.is_empty() => string_resource(Res::string::transfer_failed_unknown()),
        Message::TransferFailed(why) => string_resource_formatted(Res::string::transfer_failed(), &[&why]),
        Message::Playlist(r) => crate::playlists::refusal_text(r).map(string_resource).unwrap_or_default(),
        Message::AddedTo(name) => string_resource_formatted(Res::string::playlist_added(), &[&name]),
        Message::Tags(crate::tags::TagsMessage::Refused) => string_resource(Res::string::tags_refused()),
        Message::Tags(crate::tags::TagsMessage::Failed) => string_resource(Res::string::tags_failed()),
        Message::Remote(n) => remote_text(n),
    }
}

/// The text of a handoff's failure, in the user's language.
#[kompozable]
fn remote_text(n: crate::remote::controller::Notice) -> String {
    use crate::remote::controller::{Notice, device_name};
    match n {
        Notice::Unreachable => string_resource(Res::string::remote_unreachable()),
        Notice::NoAnswer => string_resource(Res::string::no_answer()),
        Notice::NotAllowed(device) => string_resource_formatted(Res::string::not_allowed_by(), &[&device_name(&device)]),
        Notice::TrackMissing => string_resource(Res::string::remote_track_missing()),
    }
}

/// The player's messages as it moves on (a failed track skipped), shown. Its own scope: the player's changes
/// recompose only it.
#[kompozable]
fn NoticeDrain() {
    let revision = player().revision();
    LaunchedEffect(revision, async move { drain_notices() });
}

/// The snackbar showing the messages, one at a time.
#[kompozable]
fn Messages(modifier: Modifier) {
    let host = remember(SnackbarHostState::new);
    let shown = message_state().get().map(|(n, m)| (n, message_text(m)));
    let h = host.clone();
    LaunchedEffect(shown.clone(), async move {
        let Some((n, text)) = shown else { return };
        // (shown already: by a shell before this one)
        if text.is_empty() || SHOWN_MESSAGE.fetch_max(n, Ordering::Relaxed) >= n {
            return;
        }
        named_args!(h.show_snackbar(text)).await;
        // (gone: cleared, unless another came meanwhile)
        let st = message_state();
        if st.peek().is_some_and(|(m, _)| m == n) {
            st.set(None);
        }
    });
    SnackbarHost(host, modifier = modifier);
}

// ---- the shell ----

/// The window's width in dp (the rail from 600).
#[kompozable]
pub fn window_width_dp() -> f32 {
    let density = LocalDensity.current();
    let px = LocalWindowInfo.current().container_size().width as f32;
    px / density.density
}

/// The width (dp) from which the tabs are a rail (Material's medium window).
pub const WIDE_FROM_DP: f32 = 600.0;

/// The desktop window's least size (dp of its content), under which the pages break: a narrow window (one column)
/// 330 × 720, a wide one (side by side) 600 × 430. Until KompozR shrinks the content in proportion where the window
/// is smaller than it needs.
pub const NARROW_MIN_DP: (f32, f32) = (330.0, 720.0);
pub const WIDE_MIN_DP: (f32, f32) = (WIDE_FROM_DP, 430.0);

/// The least size the window's content needs, as its layout is now (narrow or wide), told the desktop (the size the
/// user can't drag it under); nothing on Android, whose windows the system sizes.
#[kompozable]
pub fn WindowMinimum() {
    let wide = window_width_dp() >= WIDE_FROM_DP;
    let (w, h) = if wide { WIDE_MIN_DP } else { NARROW_MIN_DP };
    let density = LocalDensity.current().density;
    let size = IntSize::new((w * density).ceil() as i32, (h * density).ceil() as i32);
    let platform = LocalPlatform.current();
    // (an owner of its own, far from KompozR's smooth scaling's, which count up from 0)
    const OWNER: u64 = u64::MAX - 7;
    let told = platform.clone();
    SideEffect(move || told.get().set_content_min_size(OWNER, Some(size)));
    DisposableEffect((), move || on_dispose(move || platform.get().set_content_min_size(OWNER, None)));
}

static RAIL_WHEN_WIDE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(cfg!(target_os = "android"));

/// Whether a wide window shows the tabs as a rail: Android's (a tablet, a phone turned); the desktop keeps the pill
/// at every width (Yurt's design line).
pub fn rail_when_wide() -> bool {
    RAIL_WHEN_WIDE.load(Ordering::Relaxed)
}

/// Turns the rail of a wide window on or off (the test host's: Android's layout on it).
#[doc(hidden)]
pub fn set_rail_when_wide(on: bool) {
    RAIL_WHEN_WIDE.store(on, Ordering::Relaxed);
}

thread_local! {
    /// The shell's window's text input (its focused editor's session), as the shell last saw it.
    static TEXT_INPUT: std::cell::RefCell<Option<TextInputService>> = const { std::cell::RefCell::new(None) };
}

/// Whether a text field has the focus (its input session is open): its keys are its own.
fn typing() -> bool {
    TEXT_INPUT.with(|t| t.borrow().as_ref().is_some_and(|s| s.has_session()))
}

thread_local! {
    /// Whether Space is held down (its first key down seen, not its key up yet).
    static SPACE_HELD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether `event` is Space without a modifier.
fn is_space(event: &kompoz::ui::input::KeyEvent) -> bool {
    use kompoz::ui::input::{Key, KeyModifiers};
    event.key == Key::Spacebar && event.modifiers == KeyModifiers::None
}

/// The window's key handler before the focused path sees a key (main.rs's `on_preview_key_event`): on the desktop,
/// Space held is one press. The keyboard's repeats (more key downs before its key up) reach neither a focused button
/// nor the player; a text field keeps them (held, it types spaces).
pub fn window_key_preview(event: &kompoz::ui::input::KeyEvent) -> bool {
    use kompoz::ui::input::KeyEventType;
    if cfg!(target_os = "android") || !is_space(event) {
        return false;
    }
    match event.r#type {
        KeyEventType::KeyDown => SPACE_HELD.with(|h| h.replace(true)) && !typing(),
        KeyEventType::KeyUp => {
            SPACE_HELD.with(|h| h.set(false));
            false
        }
        _ => false,
    }
}

/// The window's key handler after the focused path left a key (main.rs's `on_key_event`): on the desktop, Space
/// plays or pauses, once a press ([`window_key_preview`] keeps its repeats out), unless a text field has the focus
/// (a field types its space from the key's typed event; the key going down comes here even then).
pub fn window_key(event: &kompoz::ui::input::KeyEvent) -> bool {
    use kompoz::ui::input::KeyEventType;
    if cfg!(target_os = "android") || !is_space(event) || typing() {
        return false;
    }
    let p = player();
    if !p.has_queue() {
        return false;
    }
    if event.r#type == KeyEventType::KeyDown {
        crate::remote::controller::toggle();
        drain_notices();
    }
    true
}

/// The screens over the library.
#[kompozable]
pub fn Shell() {
    let top = top();
    BackHandler(enabled = top != Screen::Tabs, on_back = || {
        pop();
    });
    NoticeDrain();
    // (whether a text field has the focus, for the window's keys)
    let input = LocalTextInputService.current();
    SideEffect(move || TEXT_INPUT.with(|t| *t.borrow_mut() = Some(input)));
    crate::transfers::TransferWatcher();
    crate::remote::relay::RelayWatcher();
    crate::ui::send::SendPicker();
    crate::ui::add_to_playlist::PlaylistPicker();
    // (Konrul's devices kept fresh while they or a device's page show)
    if matches!(top, Screen::Device(_) | Screen::DeviceArtist(..) | Screen::DeviceAlbum(..))
        || (top == Screen::Tabs && tab() == Tab::Devices)
    {
        crate::ui::devices::KonrulWatcher();
    }
    let wide = window_width_dp() >= WIDE_FROM_DP;
    // (the lists' places, kept while a page is over them)
    let places = Places {
        artists: remember_lazy_list_state(),
        albums: remember_lazy_grid_state(),
        tracks: remember_lazy_list_state(),
        folders: remember_lazy_list_state(),
        playlists: remember_lazy_list_state(),
    };
    // (whether the mini player shows: changes with the queue's being empty, not on each of the player's changes)
    let queued = remember(|| derived_state_of(|| player().has_queue()));
    OnGround(move || {
        match top.clone() {
            Screen::Tabs => Home(wide, places.clone(), queued.get()),
            // (each page its own: one replacing another starts at its top)
            s @ (Screen::Artist(_) | Screen::Album(_) | Screen::Folder(_)) => {
                key(&format!("{s:?}"), move || crate::ui::detail::Detail(s.clone(), local_catalog(), wide))
            }
            s @ Screen::Playlist(_) => key(&format!("{s:?}"), move || {
                let Screen::Playlist(id) = s.clone() else { return };
                crate::ui::playlist::PlaylistPage(id)
            }),
            Screen::Device(id) => crate::ui::device::DevicePage(id, wide),
            s @ (Screen::DeviceArtist(..) | Screen::DeviceAlbum(..)) => {
                key(&format!("{s:?}"), move || crate::ui::device::DeviceDetail(s.clone(), wide))
            }
            Screen::Search => crate::ui::search::SearchScreen(),
            Screen::Settings => crate::ui::settings::SettingsScreen(),
            Screen::NowPlaying => crate::ui::now_playing::NowPlaying(wide),
            Screen::Queue => crate::ui::queue::QueueScreen(),
            s @ Screen::TagEditor(_) => key(&format!("{s:?}"), move || {
                let Screen::TagEditor(ids) = s.clone() else { return };
                crate::ui::tag_editor::TagEditor(Rc::new(ids))
            }),
        }
        // (a page's mini player: the home screen has its own, over its pill)
        let page = is_page(&top);
        if page && queued.get() {
            MiniPlayer(
                Modifier.align(Alignment::BottomCenter)
                    .window_insets_padding(WindowInsets::navigation_bars())
                    .padding_sides(start = 12.dp(), end = 12.dp(), bottom = 16.dp())
                    .width_in(max = 560.dp())
                    .fill_max_width(),
            );
        }
        // (over the pill on a phone and over the mini player; on Now playing under its top bar, over the cover, as
        // its buttons fill the bottom)
        let mini = if (top == Screen::Tabs || page) && queued.get() { (MINI_PLAYER_HEIGHT_DP + 8.0).dp() } else { 0.dp() };
        let rail = wide && rail_when_wide();
        let bottom = if rail || top != Screen::Tabs { 16.dp() } else { 88.dp() } + mini;
        let shown = top.clone();
        let place = move |m: Modifier| match shown {
            Screen::NowPlaying => m
                .align(Alignment::TopCenter)
                .window_insets_padding(WindowInsets::status_bars())
                .padding_sides(top = TOP_BAR_DP.dp()),
            _ => m.align(Alignment::BottomCenter).window_insets_padding(WindowInsets::navigation_bars()).padding_sides(bottom = bottom),
        };
        // (the running transfer, where the snackbar would be: it has ended when a message comes)
        if let Some(r) = crate::transfers::running() {
            crate::ui::transfer_bar::TransferBar(
                r,
                place(Modifier.padding_sides(start = 12.dp(), end = 12.dp())).width_in(max = 560.dp()).fill_max_width(),
            );
        }
        Messages(place(Modifier));
    });
}

/// The height of a page's top bar (back and its actions): on Now playing, messages and the transfer bar show below it.
const TOP_BAR_DP: f32 = 64.0;

/// Whether `s` is a page of tracks (an artist, an album, a folder; a device's, or one of its artists or albums): the
/// mini player shows over it.
fn is_page(s: &Screen) -> bool {
    matches!(
        s,
        Screen::Artist(_)
            | Screen::Album(_)
            | Screen::Folder(_)
            | Screen::Playlist(_)
            | Screen::Device(_)
            | Screen::DeviceArtist(..)
            | Screen::DeviceAlbum(..)
    )
}

/// The room a page's list leaves at its bottom: past the mini player while something is queued.
#[kompozable]
pub fn page_bottom() -> Dp {
    let queued = remember(|| derived_state_of(|| player().has_queue()));
    16.dp() + if queued.get() { (MINI_PLAYER_HEIGHT_DP + 8.0).dp() } else { 0.dp() }
}

/// Where each list of the home screen is scrolled to.
#[derive(Clone)]
pub struct Places {
    pub artists: LazyListState,
    pub albums: LazyGridState,
    pub tracks: LazyListState,
    pub folders: LazyListState,
    pub playlists: LazyListState,
}

/// The home screen: the tab's list, search and settings at the top, the tabs in a pill (Android's a rail when wide),
/// the mini player over them while something is `queued`.
#[kompozable]
fn Home(wide: bool, places: Places, queued: bool) {
    let now = tab();
    // (the desktop's pill at every width: the bottom's room as a narrow window's)
    let rail = wide && rail_when_wide();
    Row(modifier = Modifier.fill_max_size(), content = move || {
        if rail {
            crate::ui::rail::Rail(now);
        }
        let places = places.clone();
        Box(modifier = Modifier.weight(1.0).fill_max_height(), content = move || {
            let mini = if queued { (MINI_PLAYER_HEIGHT_DP + 8.0).dp() } else { 0.dp() };
            let bottom = if rail { 16.dp() } else { 112.dp() } + mini;
            // (each tab's list its own)
            let places = places.clone();
            key(&format!("{now:?}"), move || match now {
                Tab::Artists => ArtistList(local_catalog(), places.artists.clone(), bottom),
                Tab::Albums => AlbumGrid(local_catalog(), places.albums.clone(), wide, bottom),
                Tab::Tracks => TrackList(local_catalog(), places.tracks.clone(), bottom),
                Tab::Folders => FolderList(places.folders.clone(), bottom),
                Tab::Playlists => crate::ui::playlist::PlaylistList(places.playlists.clone(), bottom),
                Tab::Devices => crate::ui::devices::DevicesTab(bottom),
            });
            TopActions(Modifier.align(Alignment::TopEnd));
            Column(
                modifier = Modifier.align(Alignment::BottomCenter)
                    .window_insets_padding(WindowInsets::navigation_bars())
                    .padding_sides(start = 12.dp(), end = 12.dp(), bottom = 16.dp()),
                horizontal_alignment = Alignment::CenterHorizontally,
                vertical_arrangement = Arrangement::spaced_by(8.dp()),
                content = move || {
                    if queued {
                        MiniPlayer(Modifier.width_in(max = 560.dp()).fill_max_width());
                    }
                    if !rail {
                        TabPill(now);
                    }
                },
            );
        });
    });
}

/// Search and settings, over the top of the list.
#[kompozable]
fn TopActions(modifier: Modifier) {
    Row(modifier = modifier.window_insets_padding(WindowInsets::status_bars()).padding(8.dp()), content = || {
        let search = string_resource(Res::string::search());
        Tip(search.clone(), move || {
            let search = search.clone();
            IconButton(
                on_click = crate::ui::search::open,
                content = move || VectorIcon(icons::search(), Some(search.clone())),
            );
        });
        let settings = string_resource(Res::string::settings());
        Tip(settings.clone(), move || {
            let settings = settings.clone();
            IconButton(
                on_click = || push(Screen::Settings),
                content = move || VectorIcon(icons::settings(), Some(settings.clone())),
            );
        });
    });
}

/// The tabs as icons in a pill of frosted glass (Sergi's): what is behind it is blurred, its icons are sharp.
#[kompozable]
fn TabPill(now: Tab) {
    let colors = MaterialTheme::color_scheme();
    let shape = RoundedCornerShape(50.dp());
    Row(
        modifier = Modifier
            .test_tag("tab_pill")
            .then(glass(Modifier, shape, 0.55))
            .padding_hv(16.dp(), 6.dp()),
        horizontal_arrangement = Arrangement::spaced_by(8.dp()),
        vertical_alignment = Alignment::CenterVertically,
        content = move || {
            for each in TABS {
                let on = now == each;
                let alpha = if on { 1.0 } else { 0.6 };
                let name = tab_name(each);
                Tip(name.clone(), move || {
                    let name = name.clone();
                    IconButton(
                        on_click = move || set_tab(each),
                        content = move || {
                            VectorIcon(
                                each.icon(),
                                Some(name.clone()),
                                tint = colors.on_surface.copy(alpha = alpha),
                                modifier = Modifier.size(26.dp()),
                            )
                        },
                    );
                });
            }
        },
    );
}

/// A page's top bar: back, the title, and the page's `actions` at the end.
#[kompozable]
pub fn BackBar(title: String, #[default(None)] actions: Option<Rc<dyn Fn()>>) {
    TopAppBar(
        colors = TopAppBarDefaults.top_app_bar_colors(
            container_color = Color::Transparent,
            scrolled_container_color = Color::Transparent
        ),
        title = move || Text(title.clone(), max_lines = 1, overflow = TextOverflow::Ellipsis),
        actions = move || {
            if let Some(a) = &actions {
                a();
            }
        },
        navigation_icon = || {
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
        },
    );
}

static IMAGE_GROUND: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(cfg!(target_os = "android"));

/// The colour laid over the desktop window's frosted glass (Yurt's design line): a little white in a light theme, a
/// little black in a dark one, the theme's background where its colours come from the wallpaper; at 75 % (light) or
/// 65 % (dark) while the system blurs behind the window, 92 % where it doesn't.
pub fn glass_tint(colors: &ColorScheme, blurred: bool) -> Color {
    let dark = ground_is_night(colors.background);
    let base = if crate::settings::get().system_colors {
        colors.background
    } else if dark {
        Color::Black
    } else {
        Color::White
    };
    let alpha = match (blurred, dark) {
        (false, _) => 0.92,
        (true, false) => 0.75,
        (true, true) => 0.65,
    };
    named_args!(base.copy(alpha = alpha))
}

/// Whether the pages rest on the plyGround images (Android's, and what a test asks for with [`set_image_ground`]);
/// the desktop keeps the painted ground until its window's frosted glass replaces it.
pub fn image_ground() -> bool {
    IMAGE_GROUND.load(Ordering::Relaxed)
}

/// Turns the image ground on or off (the test host's).
pub fn set_image_ground(on: bool) {
    IMAGE_GROUND.store(on, Ordering::Relaxed);
}

/// The plyGround ground that goes with a theme whose background is `background`: the night one for a dark theme,
/// the day one for a light one.
pub fn ground_is_night(background: Color) -> bool {
    background.luminance() < 0.5
}

/// `content` in a box over what the pages rest on: the plyGround images on Android, the window's tinted glass on
/// the desktop. Every screen of the app has it, the permission's and the first load's too: the app's own surface is
/// transparent, and the window's plain colour (the system's, not the app's theme) would show through.
#[kompozable]
pub fn OnGround(content: impl Fn() + 'static) {
    let colors = MaterialTheme::color_scheme();
    let ground = image_ground();
    let modifier = if ground {
        Modifier.fill_max_size().background(colors.background)
    } else {
        Modifier.fill_max_size().background(glass_tint(&colors, LocalWindowBackdrop.current().is_blurred()))
    };
    Box(modifier = modifier, content = move || {
        if ground {
            Ground(colors.background);
        }
        content();
    });
}

/// The plyGround ground (Sergi's): the night or the day image cropped to fill the screen, under a veil of the
/// theme's background at 0.3, so the glass over it has something to blur.
#[kompozable]
fn Ground(background: Color) {
    let night = ground_is_night(background);
    let painter = painter_resource(if night { Res::drawable::ground_night() } else { Res::drawable::ground_day() });
    Image(
        painter,
        None,
        modifier = Modifier.fill_max_size().test_tag(if night { "ground_night" } else { "ground_day" }),
        content_scale = ContentScale::Crop,
    );
    Box(modifier = Modifier.fill_max_size().background(background.copy(alpha = 0.3)).test_tag("ground_veil"), content = || {});
}

