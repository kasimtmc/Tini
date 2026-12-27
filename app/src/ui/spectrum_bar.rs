//! Tını's own progress bar (Settings' "Show the Tını progress bar"): one line that fans out into the sound's strings
//! around a spinning record, the thumb. The strings are frequency bands (KompozR's spectrum of what is heard), bass
//! bending up and treble down; they open from two record diameters behind the record's centre, are widest (one
//! diameter) at its centre, closed again at its front edge, and vibrate only where open.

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
    let vibration = energy.clamp(0.0, 1.0) * diameter * 0.12 * open * (x * wave + phase).sin();
    -slot * diameter / 2.0 * open + vibration
}

/// The record's centre on a bar `width` wide.
pub fn thumb_x(position: u64, duration: u64, width: f32, diameter: f32) -> f32 {
    let half = (diameter / 2.0).min(width / 2.0).max(0.0);
    if duration == 0 {
        return half;
    }
    let f = (position as f32 / duration as f32).clamp(0.0, 1.0);
    half + f * (width - 2.0 * half).max(0.0)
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
        assert!((string_offset(0, BANDS, 0.0, C, C, D, 0.0) + D / 2.0).abs() < 1e-3, "bass up");
        assert!((string_offset(BANDS - 1, BANDS, 0.0, C, C, D, 0.0) - D / 2.0).abs() < 1e-3, "treble down");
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
    fn thumb_bounds() {
        assert_eq!(thumb_x(5, 0, 400.0, D), D / 2.0);
        assert_eq!(thumb_x(0, 1000, 400.0, D), D / 2.0);
        assert_eq!(thumb_x(1000, 1000, 400.0, D), 400.0 - D / 2.0);
        assert_eq!(thumb_x(5000, 1000, 400.0, D), 400.0 - D / 2.0);
        let narrow = thumb_x(500, 1000, 20.0, D);
        assert!(narrow.is_finite() && narrow == 10.0, "{narrow}");
    }

    #[test]
    fn fan_near_start() {
        let f = fan(0.0, D / 2.0, D);
        assert!(f.is_finite() && (0.0..=1.0).contains(&f), "{f}");
        assert_eq!(fan(0.0, 0.0, 0.0), 0.0);
    }
}
