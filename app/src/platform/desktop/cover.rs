//! A desktop track's cover: the picture embedded in its file (the front cover, else its first), else a picture in
//! its folder named `cover`, `folder` or `front` (`.jpg`, `.jpeg`, `.png`, any case; what its bytes are decides).
//! Written as the Bridge says: a JPEG, its longest side scaled down to the size asked (a smaller one kept as it is).

use kompoz::audio_tags::AudioTags;
use kompoz::graphics::{CompressFormat, ImageBitmap, ImageRequestSize, decode_image, decode_to_image_bitmap};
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

/// A picture's bytes as a JPEG whose longest side is at most `size` (0: as it is); none if they can't be decoded.
fn scaled_jpeg(bytes: &[u8], size: u32) -> Option<Vec<u8>> {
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
    bitmap.encode_to_byte_array(CompressFormat::JPEG, QUALITY)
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
