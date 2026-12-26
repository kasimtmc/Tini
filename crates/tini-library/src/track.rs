use crate::format::{Format, format_of, khz};

/// One audio file of the phone's library, as MediaStore describes it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Track {
    /// MediaStore `_ID`.
    pub id: i64,
    /// `content://media/external/audio/media/<id>`.
    pub uri: String,
    /// `RELATIVE_PATH` + `DISPLAY_NAME`, e.g. `Music/Album/01.flac`.
    pub path: String,
    /// `DISPLAY_NAME`.
    pub name: String,
    pub mime: String,
    pub size: u64,
    /// Milliseconds.
    pub date_added: i64,
    /// Falls back to the name without its extension.
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_id: i64,
    pub album_artist: Option<String>,
    /// MediaStore `TRACK % 1000`.
    pub track: u32,
    /// `TRACK / 1000`, or `DISC_NUMBER` when present; 0 = unknown.
    pub disc: u32,
    pub duration_ms: u64,
    /// 0 = unknown.
    pub year: u32,
    /// 0 = unknown (MediaStore `SAMPLERATE`, API 34+).
    pub sample_rate: u32,
    /// 0 = unknown (API 34+).
    pub bits_per_sample: u32,
    /// Bits per second, 0 = unknown.
    pub bitrate: u32,
}

impl Track {
    pub fn format(&self) -> Format {
        format_of(&self.mime, &self.name)
    }

    pub fn playable(&self) -> bool {
        self.format().playable()
    }

    /// The format and what is known of its quality: `FLAC · 44.1 kHz · 16-bit`, `MP3 · 320 kbps`.
    pub fn format_line(&self) -> String {
        let mut parts = vec![self.format().label().to_string()];
        if self.sample_rate > 0 {
            parts.push(khz(self.sample_rate));
        }
        if self.bits_per_sample > 0 {
            parts.push(format!("{}-bit", self.bits_per_sample));
        }
        if self.bitrate > 0 {
            parts.push(format!("{} kbps", (self.bitrate + 500) / 1000));
        }
        parts.join(" · ")
    }
}
