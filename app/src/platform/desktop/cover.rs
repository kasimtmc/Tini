//! A desktop track's cover: the picture embedded in its file (the front cover, else its first), else a picture in
//! its folder named `cover`, `folder` or `front` (`.jpg`, `.jpeg`, `.png`, any case). Written as it is: the cache
//! keeps the picture's own bytes (a JPEG's or a PNG's; the image loader tells them apart and scales them).

use kompoz::audio_tags::AudioTags;
use std::path::{Path, PathBuf};

const NAMES: [&str; 3] = ["cover", "folder", "front"];
const EXTENSIONS: [&str; 3] = ["jpg", "jpeg", "png"];

/// The cover of the track at `track` written at `out`; false (nothing written) if it has none.
pub fn write_cover(track: &Path, out: &Path) -> bool {
    if let Some(bytes) = AudioTags::read(track).ok().and_then(|t| t.front_cover()).map(|p| p.data).filter(|b| !b.is_empty())
    {
        return std::fs::write(out, bytes).is_ok();
    }
    let Some(picture) = track.parent().and_then(folder_picture) else { return false };
    std::fs::copy(picture, out).is_ok()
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
