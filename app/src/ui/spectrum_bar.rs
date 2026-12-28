//! Tını's own progress bar (Settings' "Show the Tını progress bar"): one line that fans out into the sound's strings
//! around a spinning record, the thumb. The strings are frequency bands (KompozR's spectrum of what is heard), bass
//! bending up and treble down; they open from two record diameters behind the record's centre, are widest (70% of
//! its diameter, top to bottom) at its centre, closed again at its front edge, and vibrate only where open. Coloured by the cover, else the theme.

#![allow(non_snake_case)]

use crate::player::player;
use crate::remote::controller;
use crate::ui::seek_bar::Bar;
use kompoz::audio_spectrum::{AudioSpectrumState, remember_audio_spectrum};
use kompoz::graphics::material_color::palettes::DynamicTonalPalette;
use kompoz::graphics::{ImageRequestSize, decode_image};
use kompoz::material3::{dynamic_dark_color_scheme_of, dynamic_light_color_scheme_of};
use kompoz::prelude::*;
use kompoz::ui::draw::DrawScope;
use std::rc::Rc;

/// The record's diameter (15% smaller on a phone), and the bar's height.
const SCALE: f32 = if cfg!(target_os = "android") { 0.85 } else { 1.0 };
const RECORD_DP: f32 = 44.0 * SCALE;
const HEIGHT_DP: f32 = 72.0;
/// The record's label (the album's cover), across.
const LABEL_DP: f32 = 16.0 * SCALE;
/// A turntable's 33⅓ turns a minute, in degrees a second.
const SPIN: f32 = 33.333 / 60.0 * 360.0;

const RECORD: u32 = 0xFF1A_1A1A;

/// String `band`'s colour, from the theme (light, dark, the system's wallpaper colours, as the app has them): the
/// primary for the bass, through the secondary, to the tertiary for the treble.
fn string_color(band: usize, primary: Color, secondary: Color, tertiary: Color) -> Color {
    let t = band as f32 / (BANDS - 1) as f32;
    if t < 0.5 { lerp_color(primary, secondary, t * 2.0) } else { lerp_color(secondary, tertiary, (t - 0.5) * 2.0) }
}

/// The strings' colours (bass, middle, treble): the cover's palette's, as the theme would take them from it as a
/// wallpaper (dark or light as the theme is), else the theme's own `(primary, secondary, tertiary)`.
fn bar_colors(theme: (Color, Color, Color), cover: Option<&DynamicTonalPalette>, dark: bool) -> (Color, Color, Color) {
    match cover {
        None => theme,
        Some(p) => {
            let s = if dark { dynamic_dark_color_scheme_of(p) } else { dynamic_light_color_scheme_of(p) };
            (s.primary, s.secondary, s.tertiary)
        }
    }
}

/// The palette of the picture at `path` (a cover, decoded small); none if it can't be read.
fn palette_of(path: &std::path::Path) -> Option<DynamicTonalPalette> {
    let bytes = std::fs::read(path).ok().filter(|b| !b.is_empty())?;
    let image = decode_image(&bytes, ImageRequestSize::new(128, 128, true))?;
    let argb: Vec<u32> = image
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| u32::from(p[3]) << 24 | u32::from(p[0]) << 16 | u32::from(p[1]) << 8 | u32::from(p[2]))
        .collect();
    Some(DynamicTonalPalette::from_image(&argb, image.width() as usize, image.height() as usize))
}

/// Tını's own seek bar: the line, the strings around the record, the record (dragged to seek), and the times.
#[kompozable]
pub fn SpectrumBar(modifier: Modifier) {
    // (no engine yet, or the music elsewhere: no sound here, the strings lie flat)
    let spectrum = match player().playback() {
        Some(playback) => Some(remember_audio_spectrum(playback, bands = BANDS as i32, min_hz = 30.0, max_hz = 16_000.0)),
        None => None,
    };
    // (turning only with an engine here: frame by frame otherwise for nothing to show, and a test never idle)
    let playing = controller::is_playing() && spectrum.is_some();
    // (seconds the record has turned for: moved on each frame while it plays)
    let clock = remember(|| mutable_state_of(0.0f32));
    let ticking = clock.clone();
    LaunchedEffect(playing, async move {
        if !playing {
            return;
        }
        let mut last: Option<i64> = None;
        loop {
            let now = with_frame_nanos(|n| n).await;
            if let Some(l) = last {
                ticking.set(ticking.peek() + (now - l).max(0) as f32 / 1e9);
            }
            last = Some(now);
        }
    });
    let cover = controller::current().map(|t| (t.album_id, t.uri.clone()));
    // (the cover's palette, worked out off the UI thread; none while it is, and for a song without a cover)
    let path = cover.as_ref().and_then(|(album, uri)| crate::library::cover_path(*album, uri, 128));
    let palette = remember(|| mutable_state_of(None::<DynamicTonalPalette>));
    let setting = palette.clone();
    LaunchedEffect(path.clone(), async move {
        let found = match path {
            Some(p) => with_context_background(Dispatchers::IO, move || async move { palette_of(&p) }).await,
            None => None,
        };
        setting.set(found);
    });
    Bar(modifier, "spectrum_bar", record(clock.clone(), cover), strings(clock, spectrum, palette.get()));
}

/// The record: dark, grooved, a mark turning with `clock`, the cover as its label.
#[kompozable]
fn record(clock: MutableState<f32>, cover: Option<(i64, String)>) -> Rc<dyn Fn(SliderState)> {
    Rc::new(move |_: SliderState| {
        let (clock, cover) = (clock.clone(), cover.clone());
        // (the label without a cover: the theme's)
        let label = MaterialTheme::color_scheme().tertiary;
        Box(modifier = Modifier.size(RECORD_DP.dp()), content_alignment = Alignment::Center, content = move || {
            let clock = clock.clone();
            Canvas(Modifier.fill_max_size(), on_draw = move |s: &mut DrawScope| {
                let (c, r) = (s.center(), s.size().width.min(s.size().height) / 2.0);
                let px = s.density().density.max(1.0);
                named_args!(s.draw_circle(Color::from_argb(RECORD), radius = r, center = c));
                let groove = Stroke::new(0.6 * px, Stroke::DefaultMiter, StrokeCap::Round, StrokeJoin::Miter, None);
                for k in [0.85, 0.72, 0.6, 0.48] {
                    named_args!(s.draw_circle(
                        Color::from_argb(0x33FF_FFFF),
                        radius = r * k,
                        center = c,
                        style = DrawStyle::Stroke(groove.clone()),
                    ));
                }
                named_args!(s.draw_circle(label, radius = LABEL_DP / 2.0 * px, center = c));
                // (the mark that shows it turning)
                let a = (clock.get() * SPIN).to_radians();
                let (dx, dy) = (a.cos(), a.sin());
                named_args!(s.draw_line(
                    Color::from_argb(0x99FF_FFFF),
                    start = Offset::new(c.x + dx * r * 0.62, c.y + dy * r * 0.62),
                    end = Offset::new(c.x + dx * r * 0.9, c.y + dy * r * 0.9),
                    stroke_width = 1.5 * px,
                    cap = StrokeCap::Round,
                ));
            });
            if let Some((album, uri)) = cover.clone() {
                crate::ui::lists::Cover(album, uri, 64, Modifier.size(LABEL_DP.dp()).clip(CircleShape), (LABEL_DP / 2.0).dp());
            }
        });
    })
}

/// The line and the strings: played green up to the fan, the strings in it (each its band's energy, brighter on a
/// beat: lighter and thicker), dimmer ahead.
#[kompozable]
fn strings(
    clock: MutableState<f32>,
    spectrum: Option<AudioSpectrumState>,
    cover: Option<DynamicTonalPalette>,
) -> Rc<dyn Fn(SliderState)> {
    Rc::new(move |st: SliderState| {
        let f = st.coerced_value_as_fraction();
        let theme = MaterialTheme::color_scheme();
        let dark = theme.background.luminance() < 0.5;
        let (primary, secondary, tertiary) =
            bar_colors((theme.primary, theme.secondary, theme.tertiary), cover.as_ref(), dark);
        let (clock, spectrum) = (clock.clone(), spectrum.clone());
        Canvas(Modifier.fill_max_width().height(HEIGHT_DP.dp()), on_draw = move |s: &mut DrawScope| {
            let (w, h) = (s.size().width, s.size().height);
            let px = s.density().density.max(1.0);
            let d = RECORD_DP * px;
            let centre = thumb_x((f * 1_000_000.0) as u64, 1_000_000, w);
            let y = h / 2.0;
            let line = 2.5 * px;
            let (back, front) = ((centre - 2.0 * d).max(0.0), (centre + d / 2.0).min(w));
            named_args!(s.draw_line(primary, start = Offset::new(0.0, y), end = Offset::new(back, y), stroke_width = line, cap = StrokeCap::Round));
            let (bands, beat) = match &spectrum {
                Some(sp) => (sp.bands(), sp.beat()),
                None => (vec![0.0; BANDS], 0.0),
            };
            let phase = clock.get() * 9.0;
            let step = 2.0 * px;
            // (the line ahead: shaking with the whole sound near the record, still farther on)
            // (one path to the end: see-through pieces would overlap at their joints, darker there)
            let loud = (bands.iter().sum::<f32>() / BANDS as f32 * (1.0 + beat * 0.55)).min(1.0);
            let reach = (front + WAKE * d).min(w);
            let mut path = Path::new();
            path.move_to(front, y);
            let mut x = front;
            while x < reach {
                x = (x + step).min(reach);
                path.line_to(x, y + wake_offset(loud, x, front, d, phase));
            }
            if w > reach {
                path.line_to(w, y);
            }
            let stroke = Stroke::new(line, Stroke::DefaultMiter, StrokeCap::Round, StrokeJoin::Round, None);
            named_args!(s.draw_path(&path, primary, alpha = 0.35, style = DrawStyle::Stroke(stroke)));
            for band in 0..BANDS {
                let energy = (bands.get(band).copied().unwrap_or(0.0) * (1.0 + beat * 0.55)).min(1.0);
                // (on a beat: lighter, toward white, and thicker for a moment)
                let color = lerp_color(string_color(band, primary, secondary, tertiary), Color::White, beat * 0.1);
                let alpha = (0.78 + beat * 0.22).min(1.0);
                let width = (1.6 + beat * 0.3) * px;
                let at = |x: f32| Offset::new(x, y + string_offset(band, BANDS, energy, x, centre, d, phase + band as f32 * 0.9));
                let mut x = back;
                let mut from = at(x);
                while x < front {
                    x = (x + step).min(front);
                    let to = at(x);
                    named_args!(s.draw_line(color, start = from, end = to, stroke_width = width, cap = StrokeCap::Round, alpha = alpha));
                    from = to;
                }
            }
        });
    })
}

/// How many strings (frequency bands).
pub const BANDS: usize = 6;

/// The fan's opening at `x`, 0 to 1, around a record at `centre` of `diameter`.
pub fn fan(x: f32, centre: f32, diameter: f32) -> f32 {
    if !(diameter > 0.0) {
        return 0.0;
    }
    let (back, front) = (centre - 2.0 * diameter, centre + diameter / 2.0);
    if x <= back || x >= front {
        return 0.0;
    }
    let t = if x <= centre { (x - back) / (centre - back) } else { (front - x) / (front - centre) };
    smoothstep(t)
}

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// String `band`'s offset from the line at `x` (px, up negative).
pub fn string_offset(band: usize, bands: usize, energy: f32, x: f32, centre: f32, diameter: f32, phase: f32) -> f32 {
    let open = fan(x, centre, diameter);
    if open == 0.0 {
        return 0.0;
    }
    // (+1 the bass, up; -1 the treble, down)
    let slot = if bands > 1 { 1.0 - 2.0 * band.min(bands - 1) as f32 / (bands - 1) as f32 } else { 0.0 };
    let wave = std::f32::consts::TAU / (diameter * 0.8);
    // (top to bottom, loudest: 2 × (0.28 + 0.07) = 70% of the record)
    let vibration = energy.clamp(0.0, 1.0) * diameter * 0.07 * open * (x * wave + phase).sin();
    -slot * diameter * 0.28 * open + vibration
}

/// How far ahead of the record the line shakes, in record diameters.
pub const WAKE: f32 = 2.0;

/// The line's offset at `x` ahead of the record's `front` edge (px, up negative): none at the edge (where the strings
/// meet), most just past it, less and less to `WAKE` diameters on; at its loudest 20% of the record top to bottom.
pub fn wake_offset(energy: f32, x: f32, front: f32, diameter: f32, phase: f32) -> f32 {
    if !(diameter > 0.0) || x <= front || x >= front + WAKE * diameter {
        return 0.0;
    }
    let t = (x - front) / (WAKE * diameter);
    let near = smoothstep(t / 0.08) * (1.0 - t) * (1.0 - t);
    let wave = std::f32::consts::TAU / (diameter * 0.8);
    energy.clamp(0.0, 1.0) * diameter * 0.10 * near * (x * wave + phase).sin()
}

/// The record's centre on the slider's track `width` wide (KompozR's slider lays the track half a thumb in from each
/// end, so the thumb's centre runs the track's whole width).
pub fn thumb_x(position: u64, duration: u64, width: f32) -> f32 {
    if duration == 0 {
        return 0.0;
    }
    (position as f32 / duration as f32).clamp(0.0, 1.0) * width.max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const D: f32 = 40.0;
    const C: f32 = 300.0;

    #[test]
    fn fan_shape() {
        assert_eq!(fan(C, C, D), 1.0);
        assert_eq!(fan(C - 2.0 * D, C, D), 0.0);
        assert_eq!(fan(C + D / 2.0, C, D), 0.0);
        let mid = fan(C - D, C, D);
        assert!(mid > 0.0 && mid < 1.0, "{mid}");
        assert_eq!(fan(C + D, C, D), 0.0);
        assert_eq!(fan(C - 3.0 * D, C, D), 0.0);
    }

    #[test]
    fn strings_spread_and_flatten() {
        assert!((string_offset(0, BANDS, 0.0, C, C, D, 0.0) + 0.28 * D).abs() < 1e-3, "bass up");
        assert!((string_offset(BANDS - 1, BANDS, 0.0, C, C, D, 0.0) - 0.28 * D).abs() < 1e-3, "treble down");
        for band in 0..BANDS {
            assert_eq!(string_offset(band, BANDS, 1.0, C - 2.5 * D, C, D, 0.7), 0.0);
            assert_eq!(string_offset(band, BANDS, 1.0, C + D, C, D, 0.7), 0.0);
        }
        // (loud: it moves off its rest where the fan is open)
        let rest = string_offset(0, BANDS, 0.0, C - D / 2.0, C, D, 1.0);
        let loud = string_offset(0, BANDS, 1.0, C - D / 2.0, C, D, 1.0);
        assert!((rest - loud).abs() > 0.1, "{rest} {loud}");
    }

    #[test]
    fn the_strings_stay_within_seventy_percent_of_the_record() {
        let (mut top, mut bottom) = (0.0f32, 0.0f32);
        for band in 0..BANDS {
            for i in 0..=400 {
                let x = C - 2.0 * D + i as f32 * 2.5 * D / 400.0;
                for p in 0..32 {
                    let o = string_offset(band, BANDS, 1.0, x, C, D, p as f32 * 0.2);
                    (top, bottom) = (top.min(o), bottom.max(o));
                }
            }
        }
        assert!(bottom - top <= 0.7 * D + 1e-3, "{}", (bottom - top) / D);
        assert!(bottom - top >= 0.6 * D, "{}", (bottom - top) / D);
    }

    #[test]
    fn the_line_ahead_shakes_near_the_record_up_to_twenty_percent() {
        let front = C + D / 2.0;
        let most = |x: f32, energy: f32| (0..64).map(|p| wake_offset(energy, x, front, D, p as f32 * 0.1).abs()).fold(0.0f32, f32::max);
        // (quiet, behind its start, or past its reach: flat)
        assert_eq!(most(front + D / 2.0, 0.0), 0.0);
        assert_eq!(most(front - 1.0, 1.0), 0.0);
        assert_eq!(most(front + WAKE * D + 1.0, 1.0), 0.0);
        // (at the record's edge it leaves the strings' point)
        assert!(most(front, 1.0) < 1e-3);
        // (top to bottom at most 20% of the record, more near it than far)
        let all = (0..=200).map(|i| most(front + i as f32 * WAKE * D / 200.0, 1.0)).fold(0.0f32, f32::max);
        assert!(2.0 * all <= 0.2 * D + 1e-3 && 2.0 * all > 0.15 * D, "{}", 2.0 * all / D);
        assert!(most(front + 0.3 * D, 1.0) > most(front + 1.5 * D, 1.0));
        assert!(most(front + 1.5 * D, 1.0) > 0.0);
    }

    #[test]
    fn thumb_bounds() {
        // (the slider's track already lies half a thumb in from each end: the record's centre runs the track's width)
        assert_eq!(thumb_x(5, 0, 400.0), 0.0);
        assert_eq!(thumb_x(0, 1000, 400.0), 0.0);
        assert_eq!(thumb_x(500, 1000, 400.0), 200.0);
        assert_eq!(thumb_x(1000, 1000, 400.0), 400.0);
        assert_eq!(thumb_x(5000, 1000, 400.0), 400.0);
    }

    #[test]
    fn strings_take_the_themes_colours() {
        let (p, s2, t) = (Color::from_argb(0xFF00_0000), Color::from_argb(0xFF80_8080), Color::from_argb(0xFFFF_FFFF));
        assert_eq!(string_color(0, p, s2, t), p, "bass: primary");
        assert_eq!(string_color(BANDS - 1, p, s2, t), t, "treble: tertiary");
        let mid = string_color(BANDS / 2, p, s2, t);
        assert!(mid != p && mid != t, "{mid:?}");
    }

    #[test]
    fn a_cover_gives_its_colours_else_the_theme() {
        let theme = (Color::from_argb(0xFF00_0000), Color::from_argb(0xFF80_8080), Color::from_argb(0xFFFF_FFFF));
        assert_eq!(bar_colors(theme, None, true), theme);
        let cover = DynamicTonalPalette::from_seed(Color::from_argb(0xFFD0_3020));
        let dark = dynamic_dark_color_scheme_of(&cover);
        assert_eq!(bar_colors(theme, Some(&cover), true), (dark.primary, dark.secondary, dark.tertiary));
        let light = dynamic_light_color_scheme_of(&cover);
        assert_eq!(bar_colors(theme, Some(&cover), false), (light.primary, light.secondary, light.tertiary));
    }

    #[test]
    fn fan_near_start() {
        let f = fan(0.0, D / 2.0, D);
        assert!(f.is_finite() && (0.0..=1.0).contains(&f), "{f}");
        assert_eq!(fan(0.0, 0.0, 0.0), 0.0);
    }
}
