//! A desktop track's cover: the picture embedded in its file (the front cover, else its first), else a picture in
//! its folder named `cover`, `folder` or `front` (`.jpg`, `.jpeg`, `.png`, any case; what its bytes are decides).
//! Written as the Bridge says: a JPEG, its longest side scaled down to the size asked (a smaller one kept as it is),
//! a transparent picture over white (as Android's). The playlists' picked pictures are made the same way.

use kompoz::audio_tags::AudioTags;
use kompoz::graphics::{ImageBitmap, ImageRequestSize, decode_image, decode_to_image_bitmap, encode_jpeg};
use std::path::{Path, PathBuf};

const NAMES: [&str; 3] = ["cover", "folder", "front"];
const EXTENSIONS: [&str; 3] = ["jpg", "jpeg", "png"];

/// The JPEG's quality.
const QUALITY: i32 = 90;

/// The cover of the track at `track` written at `out` as a JPEG, `size` pixels at most; false (nothing written) if
/// it has none that can be decoded.
pub fn write_cover(track: &Path, out: &Path, size: u32) -> bool {
    let embedded = AudioTags::read(track).ok().and_then(|t| t.front_cover()).map(|p| p.data);
    let jpeg = embedded.and_then(|b| scaled_jpeg(&b, size)).or_else(|| {
        let picture = track.parent().and_then(folder_picture)?;
        scaled_jpeg(&std::fs::read(picture).ok()?, size)
    });
    jpeg.is_some_and(|j| std::fs::write(out, j).is_ok())
}

/// A picture's bytes as a JPEG whose longest side is at most `size` (0: as it is), what is transparent in it over
/// white; none if they can't be decoded.
pub(crate) fn scaled_jpeg(bytes: &[u8], size: u32) -> Option<Vec<u8>> {
    if bytes.is_empty() {
        return None;
    }
    let whole = decode_to_image_bitmap(bytes)?;
    let side = i32::try_from(size).unwrap_or(i32::MAX);
    let bitmap: ImageBitmap = if size == 0 || whole.width().max(whole.height()) <= side {
        whole
    } else {
        // (fitted in `size` x `size`, its longest side exactly `size`)
        decode_image(bytes, ImageRequestSize::new(side, side, false).with_exact(true))?
    };
    let mut pixels = std::sync::Arc::unwrap_or_clone(bitmap.pixels());
    over_white(&mut pixels);
    encode_jpeg(bitmap.width(), bitmap.height(), &pixels, QUALITY)
}

/// Straight RGBA pixels laid over white, opaque (JPEG has no alpha: the encoder would lay them over black).
fn over_white(rgba: &mut [u8]) {
    for p in rgba.as_chunks_mut::<4>().0 {
        let a = u32::from(p[3]);
        for c in &mut p[..3] {
            *c = ((u32::from(*c) * a + 255 * (255 - a) + 127) / 255) as u8;
        }
        p[3] = 255;
    }
}

/// The folder's cover picture: `cover` before `folder` before `front`, a `.jpg` before a `.jpeg` before a `.png`.
fn folder_picture(dir: &Path) -> Option<PathBuf> {
    let rank = |p: &Path| -> Option<usize> {
        let stem = p.file_stem()?.to_str()?.to_lowercase();
        let ext = p.extension()?.to_str()?.to_lowercase();
        let n = NAMES.iter().position(|x| *x == stem)?;
        let e = EXTENSIONS.iter().position(|x| *x == ext)?;
        Some(n * EXTENSIONS.len() + e)
    };
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .filter_map(|p| Some((rank(&p)?, p)))
        .min_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)))
        .map(|(_, p)| p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kompoz::graphics::encode_png;

    #[test]
    fn transparent_pictures_are_flattened_onto_white() {
        // (a transparent PNG: its top half clear, its bottom half a see-through red)
        let mut rgba = Vec::new();
        for i in 0..16 * 16 {
            rgba.extend_from_slice(if i < 8 * 16 { &[0, 0, 0, 0] } else { &[255, 0, 0, 128] });
        }
        let png = encode_png(16, 16, &rgba).unwrap();
        let jpeg = scaled_jpeg(&png, 0).unwrap();
        let back = decode_to_image_bitmap(&jpeg).unwrap();
        let px = back.pixels();
        let at = |x: usize, y: usize| &px[(y * 16 + x) * 4..(y * 16 + x) * 4 + 3];
        // (the clear part white, not black; the red one over white is pink; JPEG's blur kept in mind)
        assert!(at(8, 2).iter().all(|&c| c > 240), "{:?}", at(8, 2));
        let pink = at(8, 13);
        assert!(pink[0] > 235 && (100..160).contains(&pink[1]) && (100..160).contains(&pink[2]), "{pink:?}");
    }
}
