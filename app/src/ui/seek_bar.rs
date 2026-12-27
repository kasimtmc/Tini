//! The seek bar (Sergi's slider, `ui/slider.rs`, as a player's): a thin line filled up to the position, a round
//! thumb; the elapsed and total times under it, in tabular digits. Dragged, the thumb and the elapsed time follow the
//! finger, and the player seeks once it is let go.
//!
//! While the music plays on another device's Tını, its position (moved on between its states), duration and seek
//! are the remote's ([`controller`]).
//!
//! The position moves without a change of the player's state: [`live_position`] reads it every 500 ms while it
//! plays, in the small composables that show it (the seek bar, the mini player's line), so only they recompose.

use crate::player::player;
use crate::remote::controller;
use kompoz::prelude::*;
use kompoz::ui::draw::DrawScope;
use std::rc::Rc;

/// How often a shown position is read again while playing.
const POSITION_MS: u64 = 500;

/// `ms` as `m:ss`, or `h:mm:ss` from one hour.
pub fn format_time(ms: u64) -> String {
    let s = ms / 1000;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// The player's position (ms), read again every 500 ms while it plays and on each change of the player. Reading it
/// recomposes the composable it is called in: call it in a small one.
#[kompozable]
pub fn live_position() -> u64 {
    position_state().get()
}

/// [`live_position`]'s state (a seek sets it at once, before the next read).
#[kompozable]
fn position_state() -> MutableState<u64> {
    let p = player();
    let playing = controller::is_playing();
    let revision = (p.revision(), controller::revision());
    let shown = remember(|| mutable_state_of(controller::position_ms()));
    let set = shown.clone();
    LaunchedEffect((playing, revision), async move {
        loop {
            set.set(controller::position_ms());
            if !playing {
                break;
            }
            delay_ms(POSITION_MS).await;
        }
    });
    shown
}

/// How far `position` is into `duration`, 0 to 1.
pub fn fraction(position: u64, duration: u64) -> f32 {
    if duration == 0 { 0.0 } else { (position as f32 / duration as f32).clamp(0.0, 1.0) }
}

/// A text style with tabular digits (times that don't jiggle as they change).
#[kompozable]
pub fn tabular(style: TextStyle) -> TextStyle {
    let mut style = style;
    style.font_feature_settings = Some("tnum".into());
    style
}

/// The round thumb of Tını's sliders (the seek bar's, the remote volume's).
#[kompozable]
pub fn thin_thumb(colors: ColorScheme) -> Rc<dyn Fn(SliderState)> {
    Rc::new(move |_: SliderState| Box(modifier = Modifier.size(14.dp()).clip(CircleShape).background(colors.primary)))
}

/// The thin rounded track of Tını's sliders, filled up to the value.
#[kompozable]
pub fn thin_track(colors: ColorScheme) -> Rc<dyn Fn(SliderState)> {
    Rc::new(move |st: SliderState| {
        let f = st.coerced_value_as_fraction();
        Canvas(Modifier.fill_max_width().height(24.dp()), on_draw = move |s: &mut DrawScope| {
            let (w, h) = (s.size().width, s.size().height);
            let thick = 4.0 * s.density().density.max(1.0);
            let top = h / 2.0 - thick / 2.0;
            let corner = CornerRadius::new(thick / 2.0, thick / 2.0);
            named_args!(s.draw_round_rect(
                colors.on_surface.copy(alpha = 0.18),
                top_left = Offset::new(0.0, top),
                size = Size::new(w, thick),
                corner_radius = corner,
            ));
            named_args!(s.draw_round_rect(
                colors.primary,
                top_left = Offset::new(0.0, top),
                size = Size::new((f * w).max(thick), thick),
                corner_radius = corner,
            ));
        });
    })
}

/// The current track's seek bar and times.
#[kompozable]
pub fn SeekBar(modifier: Modifier) {
    let colors = MaterialTheme::color_scheme();
    Bar(modifier, "seek_bar", thin_thumb(colors), thin_track(colors));
}

/// A seek bar tagged `tag`, drawn by `thumb` and `track` (the plain one's, Tını's own record and strings), and the
/// times under it.
#[kompozable]
pub fn Bar(modifier: Modifier, tag: &'static str, thumb: Rc<dyn Fn(SliderState)>, track: Rc<dyn Fn(SliderState)>) {
    let duration = controller::duration_ms();
    let shown = position_state();
    let position = shown.get();
    // (where the finger has the thumb, while dragging)
    let drag = remember(|| mutable_state_of(None::<f32>));
    let value = drag.get().unwrap_or_else(|| fraction(position, duration));
    let elapsed = match drag.get() {
        Some(f) => (f as f64 * duration as f64) as u64,
        None => position,
    };
    let colors = MaterialTheme::color_scheme();
    let (moving, letting_go, sought) = (drag.clone(), drag.clone(), shown.clone());
    Column(modifier = modifier, content = move || {
        let state = remember(|| SliderState::new(value, 0, 0.0..=1.0));
        state.set_value(value);
        let (thumb, track) = (thumb.clone(), track.clone());
        let (moving, letting_go, sought) = (moving.clone(), letting_go.clone(), sought.clone());
        StateSlider(
            state = state,
            on_value_change = move |v: f32| moving.set(Some(v)),
            modifier = Modifier.fill_max_width().test_tag(tag),
            // (no length yet, a stream not opened: nothing to seek in)
            enabled = duration > 0,
            on_value_change_finished = Some(Rc::new(move || {
                if let Some(f) = letting_go.peek() {
                    let ms = (f as f64 * controller::duration_ms() as f64) as u64;
                    controller::seek(ms);
                    // (the thumb stays where it was let go, not back at the old position until the next read)
                    sought.set(ms);
                }
                letting_go.set(None);
            }) as Rc<dyn Fn()>),
            thumb = Some(thumb),
            track = Some(track),
        );
        let style = tabular(MaterialTheme::typography().label_medium);
        let muted = colors.on_surface_variant;
        Row(modifier = Modifier.fill_max_width(), content = move || {
            Text(format_time(elapsed), style = style.clone(), color = muted);
            Spacer(modifier = Modifier.weight(1.0));
            Text(format_time(duration), style = style.clone(), color = muted);
        });
    });
}

/// A thin line of how far the current track is (the mini player's).
#[kompozable]
pub fn ProgressLine(modifier: Modifier) {
    let duration = controller::duration_ms();
    let f = fraction(live_position(), duration);
    let colors = MaterialTheme::color_scheme();
    Canvas(modifier, on_draw = move |s: &mut DrawScope| {
        let size = s.size();
        named_args!(s.draw_rect(colors.on_surface.copy(alpha = 0.12), size = size));
        named_args!(s.draw_rect(colors.primary, size = Size::new(size.width * f, size.height)));
    });
}
