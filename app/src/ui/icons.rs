//! Tını's icons: coolicons' bulk-round set (https://github.com/krystonschwarze/coolicons), by Kryston Schwarze, under
//! the MIT license (LICENSES/coolicons.txt). The paths are the SVGs' own (`svg/<name>.svg`, 24 by 24), kept as they
//! are: the body at 40% of the color, the details at all of it.
//!
//! Each icon is an [`ImageVector`] built once, when first asked for, and shared after (as KompozR's Material icons
//! are), its paths filled black so that `Icon` tints it with the content color, the theme's: never a color of its
//! own. The icons Material mirrored right to left are mirrored too.

use kompoz::prelude::*;
use std::sync::OnceLock;

/// The alpha of an icon's body (`fill-opacity=".4"`).
const BODY: f32 = 0.4;
/// The alpha of its details.
const DETAIL: f32 = 1.0;

/// An icon of `paths` (each its alpha and SVG path data), 24 by 24 dp in a 24 by 24 viewport, built into `cell` once.
fn icon(cell: &'static OnceLock<ImageVector>, name: &str, auto_mirror: bool, paths: &[(f32, &str)]) -> ImageVector {
    cell.get_or_init(|| {
        let mut builder = ImageVector::Builder(
            format!("coolicons.{name}"),
            Dp(24.0),
            Dp(24.0),
            24.0,
            24.0,
            Color::Unspecified,
            DefaultTintBlendMode,
            auto_mirror,
        );
        for &(fill_alpha, data) in paths {
            builder.add_path_of(VectorPath {
                path_data: add_path_nodes(data),
                fill: Some(SolidColor(Color::Black)),
                fill_alpha,
                ..VectorPath::default()
            });
        }
        builder.build()
    })
    .clone()
}

/// `music-note.svg`.
const MUSIC_NOTE: &[(f32, &str)] = &[
    (BODY, "M5 17a4 4 0 1 1 8 0a4 4 0 0 1-8 0"),
    (DETAIL, "M11 8c0-.633.184-1.247.536-1.774a3.44 3.44 0 0 1 1.328-1.154c1.126-.563 2.463-.526 3.583.034l2 1a1 1 0 1 1-.894 1.788l-2-1a2.1 2.1 0 0 0-.951-.228C13.829 6.668 13 7.148 13 8v9a1 1 0 0 1-2 0Z"),
];

/// A track, a note (the Tracks tab; a track without a cover).
pub fn music_note() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "music-note", false, MUSIC_NOTE)
}

/// `playlist.svg`.
const PLAYLIST: &[(f32, &str)] = &[
    (BODY, "m17.555 10.168l3 2a2.202 2.202 0 0 1 0 3.664l-3 2c-1.054.702-2.501.442-3.2-.628A2.2 2.2 0 0 1 14 16v-4c0-.428.121-.845.355-1.204c.699-1.07 2.146-1.33 3.2-.628M16 16c0 .087.05.155.127.193c.106.053.22.04.318-.025l3-2a.203.203 0 0 0 0-.336l-3-2a.31.31 0 0 0-.318-.025A.21.21 0 0 0 16 12Z"),
    (DETAIL, "M21 5a1 1 0 0 1 0 2H3a1 1 0 0 1 0-2Zm-10 6a1 1 0 0 1 0 2H3a1 1 0 0 1 0-2Zm0 6a1 1 0 0 1 0 2H3a1 1 0 0 1 0-2Z"),
];

/// A playlist: lines and a play mark (the Playlists tab, a playlist). Mirrored right to left.
pub fn playlist() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "playlist", true, PLAYLIST)
}

/// `list-ordered.svg`.
const LIST_ORDERED: &[(f32, &str)] = &[
    (BODY, "M5.293 3.293A1 1 0 0 1 7 4v6a1 1 0 0 1-2 0V6.414l-.293.293a.999.999 0 1 1-1.414-1.414Zm3.414 13.414L6.414 19H8a1 1 0 0 1 0 2H4a1.002 1.002 0 0 1-.707-1.707l3.646-3.646A1.002 1.002 0 0 0 5 16a1 1 0 0 1-2 0a3.001 3.001 0 0 1 6 0c0 .265-.105.52-.293.707"),
    (DETAIL, "M20 6a1 1 0 0 1 0 2h-8a1 1 0 0 1 0-2Zm0 5a1 1 0 0 1 0 2h-8a1 1 0 0 1 0-2Zm0 5a1 1 0 0 1 0 2h-8a1 1 0 0 1 0-2Z"),
];

/// A numbered list: the queue (not mirrored: its digits would read backwards).
pub fn list_ordered() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "list-ordered", false, LIST_ORDERED)
}

/// `list-plus.svg`.
const LIST_PLUS: &[(f32, &str)] = &[
    (BODY, "M19 14h2a1 1 0 0 1 0 2h-2v2a1 1 0 0 1-2 0v-2h-2a1 1 0 0 1 0-2h2v-2a1 1 0 0 1 2 0Z"),
    (DETAIL, "M14 5a1 1 0 0 1 0 2H3a1 1 0 0 1 0-2Zm0 5a1 1 0 0 1 0 2H3a1 1 0 0 1 0-2Zm-4 5a1 1 0 0 1 0 2H3a1 1 0 0 1 0-2Z"),
];

/// Lines and a plus: added to a playlist. Mirrored right to left.
pub fn list_plus() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "list-plus", true, LIST_PLUS)
}

/// `mobile.svg`.
const MOBILE: &[(f32, &str)] = &[
    (BODY, "M6 7a5 5 0 0 1 5-5h2a5 5 0 0 1 5 5v10a5 5 0 0 1-5 5h-2a5 5 0 0 1-5-5Z"),
    (DETAIL, "M11 2h2a5 5 0 0 1 5 5v10a5 5 0 0 1-5 5h-2a5 5 0 0 1-5-5V7a5 5 0 0 1 5-5M8 17a3 3 0 0 0 3 3h2c.796 0 1.559-.316 2.121-.879A3 3 0 0 0 16 17V7a3 3 0 0 0-3-3h-2a3 3 0 0 0-3 3Z"),
];

/// A phone.
pub fn mobile() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "mobile", false, MOBILE)
}

/// `search.svg`.
const SEARCH: &[(f32, &str)] = &[
    (BODY, "M2 10a8 8 0 1 1 16 0a8 8 0 0 1-16 0"),
    (DETAIL, "M21.707 20.293a.999.999 0 1 1-1.414 1.414l-6-6a.999.999 0 1 1 1.414-1.414Z"),
];

/// A magnifier: search.
pub fn search() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "search", false, SEARCH)
}

/// `user.svg`.
const USER: &[(f32, &str)] = &[
    (BODY, "M7 7a5 5 0 1 1 10.001.001A5 5 0 0 1 7 7m11 15H6a1 1 0 0 1-1-1a6.9 6.9 0 0 1 .551-2.725A6.9 6.9 0 0 1 7.05 16.05A6.97 6.97 0 0 1 12 14c1.862 0 3.636.731 4.95 2.05a6.9 6.9 0 0 1 1.499 2.225c.366.862.554 1.789.551 2.725a1 1 0 0 1-1 1"),
    (DETAIL, "M5 21a7 7 0 1 1 14 0a1 1 0 0 1-2 0a5.001 5.001 0 0 0-10 0a1 1 0 0 1-2 0"),
];

/// A person: an artist.
pub fn user() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "user", false, USER)
}

/// `folder.svg`.
const FOLDER: &[(f32, &str)] = &[
    (BODY, "M10.707 3.293L12.414 5H17a5 5 0 0 1 5 5v6a5 5 0 0 1-1.464 3.536A5 5 0 0 1 17 21H7a5 5 0 0 1-5-5V6a3 3 0 0 1 3-3h5c.265 0 .52.105.707.293"),
    (DETAIL, "M11.292 6.707L9.586 5H5a.997.997 0 0 0-1 1v10a3 3 0 0 0 3 3h10a3 3 0 0 0 3-3v-6a3 3 0 0 0-3-3h-5a1 1 0 0 1-.707-.293ZM12.414 5H17a5 5 0 0 1 5 5v6a5 5 0 0 1-1.464 3.536A5 5 0 0 1 17 21H7a5 5 0 0 1-5-5V6a3 3 0 0 1 3-3h5c.265 0 .52.105.707.293Z"),
];

/// A folder.
pub fn folder() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "folder", false, FOLDER)
}

/// `pencil.svg`.
const PENCIL: &[(f32, &str)] = &[
    (BODY, "M3 20v-4c0-.265.105-.52.293-.707l10-10a3.828 3.828 0 0 1 5.414 5.414l-10 10A1 1 0 0 1 8 21H4a1 1 0 0 1-1-1"),
    (DETAIL, "M16.707 11.293a.999.999 0 1 1-1.414 1.414l-4-4a.999.999 0 1 1 1.414-1.414Z"),
];

/// A pencil: edit.
pub fn pencil() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "pencil", false, PENCIL)
}

/// `desktop.svg`.
const DESKTOP: &[(f32, &str)] = &[
    (BODY, "M3 8a5 5 0 0 1 5-5h8a5 5 0 0 1 5 5v5a5 5 0 0 1-5 5H8a5 5 0 0 1-5-5Z"),
    (DETAIL, "M4 12h16a1 1 0 0 1 0 2H4a1 1 0 0 1 0-2m5 7h6a1 1 0 0 1 0 2H9a1 1 0 0 1 0-2"),
];

/// A computer's screen.
pub fn desktop() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "desktop", false, DESKTOP)
}

/// `shuffle.svg`.
const SHUFFLE: &[(f32, &str)] = &[
    (BODY, "M9.707 8.293a.999.999 0 1 1-1.414 1.414l-6-6a.999.999 0 1 1 1.414-1.414ZM18.586 20l-4.293-4.293a.999.999 0 1 1 1.414-1.414L20 18.586V15a1 1 0 0 1 2 0v6a.997.997 0 0 1-1 1h-6a1 1 0 0 1 0-2Z"),
    (DETAIL, "M22 3v6a1 1 0 0 1-2 0V5.414L3.707 21.707a.999.999 0 1 1-1.414-1.414L18.586 4H15a1 1 0 0 1 0-2h6a.997.997 0 0 1 1 1"),
];

/// Shuffle.
pub fn shuffle() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "shuffle", false, SHUFFLE)
}

/// `repeat.svg`.
const REPEAT: &[(f32, &str)] = &[
    (BODY, "M3 10a4 4 0 0 1 4-4h10a4 4 0 0 1 4 4v4a4 4 0 0 1-4 4H7a4 4 0 0 1-4-4Z"),
    (DETAIL, "M18.586 7H7a3 3 0 0 0-3 3v1a1 1 0 0 1-2 0v-1a5 5 0 0 1 5-5h11.586l-1.293-1.293a1 1 0 0 1 1.414-1.414l3 3a1 1 0 0 1 0 1.414l-3 3a1 1 0 0 1-1.414-1.414ZM22 14a5 5 0 0 1-1.464 3.536A5 5 0 0 1 17 19H5.414l1.293 1.293a.999.999 0 1 1-1.414 1.414l-3-3a1 1 0 0 1 0-1.414l3-3a.999.999 0 1 1 1.414 1.414L5.414 17H17a3 3 0 0 0 3-3v-1a1 1 0 0 1 2 0Z"),
];

/// Repeat.
pub fn repeat() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "repeat", false, REPEAT)
}

/// `repeat-one.svg`.
const REPEAT_ONE: &[(f32, &str)] = &[
    (BODY, "M3 10a4 4 0 0 1 4-4h10a4 4 0 0 1 4 4v4a4 4 0 0 1-4 4H7a4 4 0 0 1-4-4Z"),
    (DETAIL, "M17.293 8.293L18.586 7H7a3 3 0 0 0-3 3v1a1 1 0 0 1-2 0v-1a5 5 0 0 1 5-5h11.586l-1.293-1.293a1 1 0 0 1 1.414-1.414l3 3a1 1 0 0 1 0 1.414l-3 3a1 1 0 0 1-1.414-1.414m-8 2l2-2A1 1 0 0 1 13 9v6a1 1 0 0 1-2 0v-3.586l-.293.293a.999.999 0 1 1-1.414-1.414M22 13v1a5 5 0 0 1-1.464 3.536A5 5 0 0 1 17 19H5.414l1.293 1.293a.999.999 0 1 1-1.414 1.414l-3-3a1 1 0 0 1 0-1.414l3-3a.999.999 0 1 1 1.414 1.414L5.414 17H17a3 3 0 0 0 3-3v-1a1 1 0 0 1 2 0"),
];

/// Repeat one.
pub fn repeat_one() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "repeat-one", false, REPEAT_ONE)
}

/// `play.svg`.
const PLAY: &[(f32, &str)] = &[
    (BODY, "m11.12 3.608l8 5a4 4 0 0 1 0 6.784l-8 5A4.001 4.001 0 0 1 5 17V7a4 4 0 0 1 6.12-3.392"),
    (DETAIL, "M19.12 8.608a4 4 0 0 1 0 6.784l-8 5A4.001 4.001 0 0 1 5 17V7a4 4 0 0 1 6.12-3.392ZM7 7v10a2 2 0 0 0 3.06 1.696l8-5a1.998 1.998 0 0 0 0-3.392l-8-5A2 2 0 0 0 7 7"),
];

/// Play.
pub fn play() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "play", false, PLAY)
}

/// `pause.svg`.
const PAUSE: &[(f32, &str)] = &[
    (BODY, "M3 5a3 3 0 0 1 3-3h1a3 3 0 0 1 3 3v14a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3Zm11 0a3 3 0 0 1 3-3h1a3 3 0 0 1 3 3v14a3 3 0 0 1-3 3h-1a3 3 0 0 1-3-3Z"),
    (DETAIL, "M3 5a3 3 0 0 1 3-3h1a3 3 0 0 1 3 3v14a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3Zm11 0a3 3 0 0 1 3-3h1a3 3 0 0 1 3 3v14a3 3 0 0 1-3 3h-1a3 3 0 0 1-3-3ZM5 5v14a1 1 0 0 0 1 1h1a1 1 0 0 0 1-1V5a.997.997 0 0 0-1-1H6a.997.997 0 0 0-1 1m11 0v14a1 1 0 0 0 1 1h1a1 1 0 0 0 1-1V5a1 1 0 0 0-1-1h-1a.997.997 0 0 0-1 1"),
];

/// Pause.
pub fn pause() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "pause", false, PAUSE)
}

/// `skip-back.svg`.
const SKIP_BACK: &[(f32, &str)] = &[
    (BODY, "M14.781 4.672A4 4 0 0 1 21 8v8a4 4 0 0 1-6.219 3.328l-6-4a4 4 0 0 1 0-6.656Z"),
    (DETAIL, "M5 5v14a1 1 0 0 1-2 0V5a1 1 0 0 1 2 0"),
];

/// The previous track.
pub fn skip_back() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "skip-back", false, SKIP_BACK)
}

/// `skip-forward.svg`.
const SKIP_FORWARD: &[(f32, &str)] = &[
    (BODY, "m9.219 4.672l6 4a4 4 0 0 1 0 6.656l-6 4A4 4 0 0 1 3 16V8a4 4 0 0 1 6.219-3.328"),
    (DETAIL, "M21 5v14a1 1 0 0 1-2 0V5a1 1 0 0 1 2 0"),
];

/// The next track.
pub fn skip_forward() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "skip-forward", false, SKIP_FORWARD)
}

/// `more-vertical.svg`.
const MORE_VERTICAL: &[(f32, &str)] = &[
    (DETAIL, "M10.158 5.221a2 2 0 1 1 3.684 1.558a2 2 0 0 1-3.684-1.558m0 6a2 2 0 1 1 3.684 1.558a2 2 0 0 1-3.684-1.558m0 6a2 2 0 1 1 3.684 1.558a2 2 0 0 1-3.684-1.558"),
];

/// Three dots, one above the other: more options.
pub fn more_vertical() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "more-vertical", false, MORE_VERTICAL)
}

/// `drag-vertical.svg`.
const DRAG_VERTICAL: &[(f32, &str)] = &[
    (DETAIL, "M7.158 5.221a2 2 0 1 1 3.684 1.558a2 2 0 0 1-3.684-1.558m6 0a2 2 0 1 1 3.684 1.558a2 2 0 0 1-3.684-1.558m-6 6a2 2 0 1 1 3.684 1.558a2 2 0 0 1-3.684-1.558m6 0a2 2 0 1 1 3.684 1.558a2 2 0 0 1-3.684-1.558m-6 6a2 2 0 1 1 3.684 1.558a2 2 0 0 1-3.684-1.558m6 0a2 2 0 1 1 3.684 1.558a2 2 0 0 1-3.684-1.558"),
];

/// Six dots: a drag handle.
pub fn drag_vertical() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "drag-vertical", false, DRAG_VERTICAL)
}

/// `paper-plane.svg`.
const PAPER_PLANE: &[(f32, &str)] = &[
    (BODY, "m11.684 5.051l6-2a2.582 2.582 0 0 1 3.265 3.265l-4 12c-.187.56-.612.986-1.178 1.159c-.476.145-.981.098-1.449-.058a3.7 3.7 0 0 1-1.25-.728a4 4 0 0 1-.966-1.242l-1-2a5.72 5.72 0 0 0-2.553-2.553l-2-1a4 4 0 0 1-1.242-.966a3.7 3.7 0 0 1-.728-1.25c-.156-.468-.203-.973-.058-1.449a1.78 1.78 0 0 1 1.159-1.178Z"),
    (DETAIL, "m10.293 12.293l3-3a.999.999 0 1 1 1.414 1.414l-3 3a.999.999 0 1 1-1.414-1.414"),
];

/// A paper plane: send. Mirrored right to left.
pub fn paper_plane() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "paper-plane", true, PAPER_PLANE)
}

/// `arrow-left.svg`.
const ARROW_LEFT: &[(f32, &str)] = &[
    (DETAIL, "M7.414 11H19a1 1 0 0 1 0 2H7.414l3.293 3.293a.999.999 0 1 1-1.414 1.414l-5-5a1 1 0 0 1 0-1.414l5-5a.999.999 0 1 1 1.414 1.414Z"),
];

/// An arrow to the start: back. Mirrored right to left.
pub fn arrow_left() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "arrow-left", true, ARROW_LEFT)
}

/// `settings.svg`.
const SETTINGS: &[(f32, &str)] = &[
    (BODY, "m22.99 11.693l.01.597c0 .287.003.576-.014.863a3 3 0 0 1-.137.773c-.229.686-.655 1.206-1.257 1.592c-.245.157-.502.296-.756.436l-.36.2q-.035.019-.069.035l-.045.024a1 1 0 0 0-.307.316l-.036.055l-.03.049q-.022.043-.047.087a1.1 1.1 0 0 0-.112.438v.101l.01.436c.004.298.013.597-.001.894a2.89 2.89 0 0 1-1.303 2.316c-.256.173-.524.327-.79.483l-.476.272c-.469.278-.999.617-1.544.714a3.2 3.2 0 0 1-1.23-.017a3 3 0 0 1-.707-.264c-.272-.14-.534-.301-.797-.458l-.354-.214l-.094-.053a.95.95 0 0 0-.445-.118L12 21.242l-.099.008a.95.95 0 0 0-.496.146l-.065.036l-.319.192c-.251.153-.502.308-.763.443c-.626.323-1.317.439-2.012.29a3 3 0 0 1-.701-.255c-.27-.133-.53-.286-.791-.434l-.504-.288c-.261-.154-.525-.305-.776-.474a3.2 3.2 0 0 1-.566-.475a2.94 2.94 0 0 1-.747-1.852c-.015-.304-.005-.609-.001-.913l.01-.398v-.1a1.1 1.1 0 0 0-.101-.424a4 4 0 0 1-.102-.18a1.2 1.2 0 0 0-.325-.348l-.118-.062l-.367-.204c-.258-.146-.519-.289-.768-.451a2.96 2.96 0 0 1-1.231-1.572a3.2 3.2 0 0 1-.134-.773c-.017-.282-.014-.565-.014-.846L1 11.73c0-.291-.003-.584.014-.875c.016-.264.054-.53.137-.781c.229-.686.655-1.206 1.257-1.592c.248-.159.508-.3.766-.442l.349-.188l.003-.002q.054-.033.111-.063c.158-.108.238-.22.344-.371l.03-.049q.022-.044.047-.087c.069-.136.105-.286.112-.438v-.1l-.01-.427c-.004-.298-.013-.597.001-.895c.048-.972.497-1.779 1.303-2.325c.256-.173.524-.327.79-.483l.482-.276l.013-.007c.461-.269.993-.608 1.525-.703a3.1 3.1 0 0 1 1.23.017c.246.054.483.15.707.264c.274.141.536.302.8.46l.333.203l.061.034l.051.028a.95.95 0 0 0 .432.118h.224a.95.95 0 0 0 .483-.146l.065-.036l.266-.16l.067-.044c.472-.285.954-.589 1.497-.712a3 3 0 0 1 1.264-.009c.539.118 1.018.42 1.492.689l.504.288c.261.154.525.305.776.474c.204.138.399.293.566.475c.467.517.713 1.16.747 1.851c.014.3.005.602.001.903l-.01.419v.1a1.06 1.06 0 0 0 .159.525q.034.056.066.113c.079.123.186.225.307.307q.057.03.113.063l.002.002l.349.188l.017.01c.267.151.538.298.794.466c.568.366.993.915 1.205 1.557c.08.25.118.512.134.773c.017.282.014.565.014.847M8 12a4 4 0 1 0 8 0a4 4 0 0 0-8 0"),
    (DETAIL, "M7.393 10.053a5.001 5.001 0 1 1 9.213 3.896a5.001 5.001 0 0 1-9.213-3.896m1.842 3.114a3.002 3.002 0 0 0 5.529-2.334a3.001 3.001 0 0 0-5.529 2.334"),
];

/// A gear: settings.
pub fn settings() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "settings", false, SETTINGS)
}

/// `reload.svg`.
const RELOAD: &[(f32, &str)] = &[
    (BODY, "M4.384 12a7.617 7.617 0 1 1 15.233 0a7.617 7.617 0 1 1-15.233 0"),
    (DETAIL, "M5.001 10H5a.997.997 0 0 1-1-1V3a1 1 0 0 1 2 0v2.817a8.615 8.615 0 0 1 13.919 2.789a.999.999 0 1 1-1.838.788A6.615 6.615 0 0 0 6.729 8H11a1 1 0 0 1 0 2Zm12.27 6H13a1 1 0 0 1 0-2h6a1 1 0 0 1 1 1v6a1 1 0 0 1-2 0v-2.817a8.615 8.615 0 0 1-13.919-2.789a.999.999 0 1 1 1.838-.788A6.614 6.614 0 0 0 17.271 16"),
];

/// Arrows round: refresh.
pub fn reload() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "reload", false, RELOAD)
}

/// `download.svg`.
const DOWNLOAD: &[(f32, &str)] = &[
    (BODY, "M8 19h8a3 3 0 0 0 3-3a1 1 0 0 1 2 0a5 5 0 0 1-1.464 3.536A4.98 4.98 0 0 1 16 21H8a4.98 4.98 0 0 1-3.536-1.464A5 5 0 0 1 3 16a1 1 0 0 1 2 0a3 3 0 0 0 3 3"),
    (DETAIL, "m11.293 16.707l-4-4a.999.999 0 1 1 1.414-1.414L11 13.586V4a1 1 0 0 1 2 0v9.586l2.293-2.293a.999.999 0 1 1 1.414 1.414l-4 4a1 1 0 0 1-1.414 0"),
];

/// An arrow down to a tray: download.
pub fn download() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "download", false, DOWNLOAD)
}

/// `devices.svg`.
const DEVICES: &[(f32, &str)] = &[
    (BODY, "M14 13a4 4 0 0 1 8 0v4a4 4 0 0 1-8 0Z"),
    (DETAIL, "M15 5H7a3 3 0 0 0-3 3v4a3 3 0 0 0 3 3h4a1 1 0 0 1 0 2H7a5 5 0 0 1-5-5V8a5 5 0 0 1 5-5h8a3 3 0 0 1 3 3a1 1 0 0 1-2 0a1 1 0 0 0-1-1"),
];

/// A screen and a phone: devices.
pub fn devices() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "devices", false, DEVICES)
}

/// `trash.svg`.
const TRASH: &[(f32, &str)] = &[
    (BODY, "M6 5h12a1 1 0 0 1 1 1v11a5 5 0 0 1-1.464 3.536A5 5 0 0 1 14 22h-4a5 5 0 0 1-5-5V6a1 1 0 0 1 1-1"),
    (DETAIL, "M16.874 5H20a1 1 0 0 1 0 2H4a1 1 0 0 1 0-2h3.126A4 4 0 0 1 11 2h2a3.996 3.996 0 0 1 3.874 3M13 4h-2c-.715 0-1.376.38-1.733 1h5.466A1.99 1.99 0 0 0 13 4"),
];

/// A bin: delete.
pub fn trash() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "trash", false, TRASH)
}

/// `vinyl.svg`.
const VINYL: &[(f32, &str)] = &[
    (BODY, "M2.786 8.107C4.936 3.02 10.804.639 15.892 2.788s7.469 8.016 5.32 13.104s-8.016 7.469-13.104 5.32S.637 13.195 2.786 8.107M12 11a1 1 0 1 0 0 2a1 1 0 0 0 0-2"),
    (DETAIL, "M5.55 9.275a7 7 0 0 1 1.5-2.225a7 7 0 0 1 2.225-1.5A6.9 6.9 0 0 1 12 5a1 1 0 0 1 0 2a4.97 4.97 0 0 0-3.536 1.464A4.97 4.97 0 0 0 7 12a1 1 0 0 1-2 0a6.9 6.9 0 0 1 .55-2.725m12.9 5.45a7 7 0 0 1-1.5 2.225a7 7 0 0 1-2.225 1.5A6.9 6.9 0 0 1 12 19a1 1 0 0 1 0-2a4.97 4.97 0 0 0 3.536-1.464A4.97 4.97 0 0 0 17 12a1 1 0 0 1 2 0a6.9 6.9 0 0 1-.55 2.725"),
];

/// A record: an album.
pub fn vinyl() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "vinyl", false, VINYL)
}

/// `plus.svg`.
const PLUS: &[(f32, &str)] = &[
    (DETAIL, "M13 11h5a1 1 0 0 1 0 2h-5v5a1 1 0 0 1-2 0v-5H6a1 1 0 0 1 0-2h5V6a1 1 0 0 1 2 0Z"),
];

/// A plus: add.
pub fn plus() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "plus", false, PLUS)
}

/// `close.svg`.
const CLOSE: &[(f32, &str)] = &[
    (DETAIL, "m12 10.586l5.293-5.293a.999.999 0 1 1 1.414 1.414L13.414 12l5.293 5.293a.999.999 0 1 1-1.414 1.414L12 13.414l-5.293 5.293a.999.999 0 1 1-1.414-1.414L10.586 12L5.293 6.707a.999.999 0 1 1 1.414-1.414Z"),
];

/// A cross: take out (a folder from the list).
pub fn close() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "close", false, CLOSE)
}

/// `waveform.svg`.
const WAVEFORM: &[(f32, &str)] = &[
    (DETAIL, "M13 21a1 1 0 0 1-2 0V3a1 1 0 0 1 2 0Zm-4-3a1 1 0 0 1-2 0V6a1 1 0 0 1 2 0Zm8-1a1 1 0 0 1-2 0V7a1 1 0 0 1 2 0ZM5 14a1 1 0 0 1-2 0v-4a1 1 0 0 1 2 0Zm16 0a1 1 0 0 1-2 0v-4a1 1 0 0 1 2 0Z"),
];

/// Bars of a sound: what plays now.
pub fn waveform() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "waveform", false, WAVEFORM)
}

/// `speaker.svg`.
const SPEAKER: &[(f32, &str)] = &[
    (BODY, "M4 7a5 5 0 0 1 5-5h6a5 5 0 0 1 5 5v10a5 5 0 0 1-1.464 3.536A5 5 0 0 1 15 22H9a5 5 0 0 1-5-5Z"),
    (DETAIL, "M12 6h.01a1 1 0 0 1 0 2H12a1 1 0 0 1 0-2m-4 8a4 4 0 1 1 8 0a4 4 0 0 1-8 0m2 0a2 2 0 1 0 3.999.001A2 2 0 0 0 10 14"),
];

/// A speaker: where the music plays (the output).
pub fn speaker() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "speaker", false, SPEAKER)
}

/// `check.svg`.
const CHECK: &[(f32, &str)] = &[
    (DETAIL, "m10 14.586l7.293-7.293a.999.999 0 1 1 1.414 1.414l-8 8a1 1 0 0 1-1.414 0l-4-4a.999.999 0 1 1 1.414-1.414Z"),
];

/// A tick: the one chosen.
pub fn check() -> ImageVector {
    static ICON: OnceLock<ImageVector> = OnceLock::new();
    icon(&ICON, "check", false, CHECK)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The paths an icon draws.
    fn paths(icon: &ImageVector) -> Vec<&VectorPath> {
        icon.root()
            .children
            .iter()
            .filter_map(|n| match n {
                VectorNode::Path(p) => Some(p),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn an_icon_has_its_body_at_40_percent_and_its_details_whole_tinted_by_the_theme() {
        let note = music_note();
        assert_eq!((note.default_width(), note.viewport_width()), (Dp(24.0), 24.0));
        let p = paths(&note);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].fill_alpha, 0.4);
        assert_eq!(p[1].fill_alpha, 1.0);
        assert!(p.iter().all(|p| p.fill == Some(SolidColor(Color::Black)) && !p.path_data.is_empty()));
        // (no color of its own: one color, tinted by Icon's)
        assert!(note.is_tintable());
        assert!(!note.tint_color().is_specified());
        // (built once, shared after)
        assert_eq!(music_note().id(), note.id());
        assert!(arrow_left().auto_mirror() && !search().auto_mirror());
    }
}
