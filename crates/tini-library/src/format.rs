/// An audio file's format, decided from its extension and MIME type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    Flac,
    Mp3,
    Opus,
    Vorbis,
    Wav,
    Aac,
    Alac,
    Aiff,
    Dsd,
    WavPack,
    Ape,
    Other,
}

/// The format of a file. The extension decides when it is unambiguous; `.ogg`/`.oga` and
/// `.m4a`/`.mp4`/`.aac` also look at the MIME type.
pub fn format_of(mime: &str, name: &str) -> Format {
    let mime = mime.to_ascii_lowercase();
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "flac" => Format::Flac,
        "mp3" => Format::Mp3,
        "opus" => Format::Opus,
        "wav" => Format::Wav,
        "aif" | "aiff" | "aifc" => Format::Aiff,
        "dsf" | "dff" => Format::Dsd,
        "wv" => Format::WavPack,
        "ape" => Format::Ape,
        "ogg" | "oga" => {
            if mime == "audio/opus" {
                Format::Opus
            } else {
                Format::Vorbis
            }
        }
        "m4a" | "mp4" | "aac" => {
            if mime.contains("alac") {
                Format::Alac
            } else {
                Format::Aac
            }
        }
        _ => Format::Other,
    }
}

impl Format {
    /// Whether KompozR's MediaCodec engine plays it.
    pub fn playable(self) -> bool {
        matches!(self, Format::Flac | Format::Mp3 | Format::Opus | Format::Vorbis | Format::Wav | Format::Aac)
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Flac => "FLAC",
            Format::Mp3 => "MP3",
            Format::Opus => "Opus",
            Format::Vorbis => "Vorbis",
            Format::Wav => "WAV",
            Format::Aac => "AAC",
            Format::Alac => "ALAC",
            Format::Aiff => "AIFF",
            Format::Dsd => "DSD",
            Format::WavPack => "WavPack",
            Format::Ape => "APE",
            Format::Other => "Other",
        }
    }
}

/// Kilohertz with one decimal, trimmed when it is `.0` (48 kHz, 44.1 kHz).
pub(crate) fn khz(hz: u32) -> String {
    let tenths = (hz + 50) / 100;
    if tenths % 10 == 0 { format!("{} kHz", tenths / 10) } else { format!("{}.{} kHz", tenths / 10, tenths % 10) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Track;

    #[test]
    fn format_by_mime_and_extension() {
        assert_eq!(format_of("audio/flac", "a.flac"), Format::Flac);
        assert_eq!(format_of("audio/mpeg", "a.mp3"), Format::Mp3);
        assert_eq!(format_of("audio/ogg", "a.opus"), Format::Opus);
        assert_eq!(format_of("audio/ogg", "a.ogg"), Format::Vorbis);
        assert_eq!(format_of("audio/x-wav", "a.wav"), Format::Wav);
        assert_eq!(format_of("audio/mp4", "a.m4a"), Format::Aac);
        assert_eq!(format_of("audio/x-aiff", "a.aif"), Format::Aiff);
        assert_eq!(format_of("application/octet-stream", "a.dsf"), Format::Dsd);
        assert_eq!(format_of("audio/x-wavpack", "a.wv"), Format::WavPack);
        assert_eq!(format_of("audio/x-ape", "a.ape"), Format::Ape);
        assert_eq!(format_of("audio/alac", "a.m4a"), Format::Alac);
    }

    #[test]
    fn playable_set() {
        for f in [Format::Flac, Format::Mp3, Format::Opus, Format::Vorbis, Format::Wav, Format::Aac] {
            assert!(f.playable(), "{f:?}");
        }
        for f in [Format::Alac, Format::Aiff, Format::Dsd, Format::WavPack, Format::Ape, Format::Other] {
            assert!(!f.playable(), "{f:?}");
        }
    }

    #[test]
    fn format_line_shows_what_is_known() {
        let flac = Track {
            mime: "audio/flac".into(),
            name: "a.flac".into(),
            sample_rate: 44100,
            bits_per_sample: 16,
            ..Track::default()
        };
        assert_eq!(flac.format_line(), "FLAC · 44.1 kHz · 16-bit");
        let mp3 = Track { mime: "audio/mpeg".into(), name: "a.mp3".into(), bitrate: 320_000, ..Track::default() };
        assert_eq!(mp3.format_line(), "MP3 · 320 kbps");
        let bare = Track { mime: "audio/flac".into(), name: "a.flac".into(), ..Track::default() };
        assert_eq!(bare.format_line(), "FLAC");
        let k48 = Track { name: "a.flac".into(), sample_rate: 48000, ..Track::default() };
        assert_eq!(k48.format_line(), "FLAC · 48 kHz");
    }
}
