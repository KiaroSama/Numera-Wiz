//! Canonical FFmpeg 9.1 import and export format registry shared across GUI, Web, CLI, and MCP.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const LIST_COMMAND: &str = "media.formats.list";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FormatCategory {
    Video,
    Audio,
    Image,
    Subtitle,
}

#[derive(Debug, Clone, Serialize, JsonSchema, PartialEq, Eq)]
pub struct MediaFormatSpec {
    pub category: FormatCategory,
    pub label: &'static str,
    pub demuxer: &'static str,
    pub muxer: Option<&'static str>,
    pub extensions: &'static [&'static str],
    pub notes: &'static str,
}

pub const SUPPORTED_FORMATS: &[MediaFormatSpec] = &[
    // Video & containers
    MediaFormatSpec {
        category: FormatCategory::Video,
        label: "Matroska / WebM",
        demuxer: "matroska",
        muxer: Some("matroska"),
        extensions: &["mkv", "mka", "webm"],
        notes: "Full multi-track video, audio, subtitle, chapter, and tag support",
    },
    MediaFormatSpec {
        category: FormatCategory::Video,
        label: "MP4 / QuickTime / 3GP",
        demuxer: "mov",
        muxer: Some("mp4"),
        extensions: &["mp4", "mov", "m4v", "3gp", "3g2", "mj2"],
        notes: "H.264/HEVC/AV1/ProRes; external data references disabled for safety",
    },
    MediaFormatSpec {
        category: FormatCategory::Video,
        label: "AVI",
        demuxer: "avi",
        muxer: Some("avi"),
        extensions: &["avi"],
        notes: "RIFF audio-video interleave container",
    },
    MediaFormatSpec {
        category: FormatCategory::Video,
        label: "MPEG Transport Stream",
        demuxer: "mpegts",
        muxer: Some("mpegts"),
        extensions: &["ts", "m2ts", "mts"],
        notes: "Broadcast and camera transport streams (188/192-byte packets)",
    },
    MediaFormatSpec {
        category: FormatCategory::Video,
        label: "MPEG Program Stream",
        demuxer: "mpeg",
        muxer: Some("mpeg"),
        extensions: &["mpg", "mpeg", "vob", "m2p"],
        notes: "MPEG-1/2 program stream and DVD VOB media",
    },
    MediaFormatSpec {
        category: FormatCategory::Video,
        label: "Flash Video (FLV)",
        demuxer: "flv",
        muxer: Some("flv"),
        extensions: &["flv"],
        notes: "Legacy streaming video container",
    },
    MediaFormatSpec {
        category: FormatCategory::Video,
        label: "ASF / Windows Media",
        demuxer: "asf",
        muxer: Some("asf"),
        extensions: &["wmv", "asf", "wma"],
        notes: "Windows Media Video and Audio container",
    },
    MediaFormatSpec {
        category: FormatCategory::Video,
        label: "MXF",
        demuxer: "mxf",
        muxer: Some("mxf"),
        extensions: &["mxf"],
        notes: "Broadcast Material Exchange Format",
    },
    MediaFormatSpec {
        category: FormatCategory::Video,
        label: "NUT",
        demuxer: "nut",
        muxer: Some("nut"),
        extensions: &["nut"],
        notes: "FFmpeg native lossless interchange container",
    },
    MediaFormatSpec {
        category: FormatCategory::Video,
        label: "IVF",
        demuxer: "ivf",
        muxer: Some("ivf"),
        extensions: &["ivf"],
        notes: "Raw VP8/VP9/AV1 frame container",
    },
    MediaFormatSpec {
        category: FormatCategory::Video,
        label: "YUV4MPEG2",
        demuxer: "yuv4mpegpipe",
        muxer: Some("yuv4mpegpipe"),
        extensions: &["y4m"],
        notes: "Uncompressed planar video sequence",
    },
    MediaFormatSpec {
        category: FormatCategory::Video,
        label: "DV",
        demuxer: "dv",
        muxer: Some("dv"),
        extensions: &["dv"],
        notes: "Digital Video camcorder stream",
    },
    MediaFormatSpec {
        category: FormatCategory::Video,
        label: "Ogg Media",
        demuxer: "ogg",
        muxer: Some("ogg"),
        extensions: &["ogg", "ogv", "oga", "opus"],
        notes: "Theora, Vorbis, and Opus streams",
    },
    // Audio
    MediaFormatSpec {
        category: FormatCategory::Audio,
        label: "WAV / RF64",
        demuxer: "wav",
        muxer: Some("wav"),
        extensions: &["wav", "rf64"],
        notes: "Linear PCM with RIFF/RF64 cue inspection",
    },
    MediaFormatSpec {
        category: FormatCategory::Audio,
        label: "FLAC",
        demuxer: "flac",
        muxer: Some("flac"),
        extensions: &["flac"],
        notes: "Free Lossless Audio Codec",
    },
    MediaFormatSpec {
        category: FormatCategory::Audio,
        label: "MP3",
        demuxer: "mp3",
        muxer: Some("mp3"),
        extensions: &["mp3"],
        notes: "MPEG Layer III audio with ID3 tags",
    },
    MediaFormatSpec {
        category: FormatCategory::Audio,
        label: "AAC (ADTS)",
        demuxer: "aac",
        muxer: Some("adts"),
        extensions: &["aac"],
        notes: "Raw ADTS Advanced Audio Coding stream",
    },
    MediaFormatSpec {
        category: FormatCategory::Audio,
        label: "M4A Audio",
        demuxer: "mov",
        muxer: Some("ipod"),
        extensions: &["m4a"],
        notes: "ISO Base Media audio-only container",
    },
    MediaFormatSpec {
        category: FormatCategory::Audio,
        label: "AIFF / AIFC",
        demuxer: "aiff",
        muxer: Some("aiff"),
        extensions: &["aiff", "aif", "aifc"],
        notes: "Uncompressed big-endian PCM audio",
    },
    MediaFormatSpec {
        category: FormatCategory::Audio,
        label: "AC-3 / E-AC-3",
        demuxer: "ac3",
        muxer: Some("ac3"),
        extensions: &["ac3", "eac3"],
        notes: "Dolby Digital surround bitstreams",
    },
    MediaFormatSpec {
        category: FormatCategory::Audio,
        label: "Core Audio Format",
        demuxer: "caf",
        muxer: Some("caf"),
        extensions: &["caf"],
        notes: "High-capacity PCM/compressed audio container",
    },
    MediaFormatSpec {
        category: FormatCategory::Audio,
        label: "WavPack",
        demuxer: "wv",
        muxer: Some("wv"),
        extensions: &["wv"],
        notes: "Hybrid lossless/lossy audio compression",
    },
    // Still images
    MediaFormatSpec {
        category: FormatCategory::Image,
        label: "PNG",
        demuxer: "png_pipe",
        muxer: Some("image2"),
        extensions: &["png"],
        notes: "Static lossless RGBA image (APNG routed separately)",
    },
    MediaFormatSpec {
        category: FormatCategory::Image,
        label: "JPEG",
        demuxer: "jpeg_pipe",
        muxer: Some("image2"),
        extensions: &["jpg", "jpeg"],
        notes: "Baseline/progressive JPEG still frame",
    },
    MediaFormatSpec {
        category: FormatCategory::Image,
        label: "GIF",
        demuxer: "gif",
        muxer: Some("gif"),
        extensions: &["gif"],
        notes: "Animated and static indexed-color graphics",
    },
    MediaFormatSpec {
        category: FormatCategory::Image,
        label: "WebP",
        demuxer: "webp_pipe",
        muxer: Some("webp"),
        extensions: &["webp"],
        notes: "Modern lossy/lossless still and animated images",
    },
    MediaFormatSpec {
        category: FormatCategory::Image,
        label: "BMP",
        demuxer: "bmp_pipe",
        muxer: Some("image2"),
        extensions: &["bmp"],
        notes: "Windows bitmap image",
    },
    MediaFormatSpec {
        category: FormatCategory::Image,
        label: "TIFF",
        demuxer: "tiff_pipe",
        muxer: Some("image2"),
        extensions: &["tif", "tiff"],
        notes: "Tagged Image File Format",
    },
    MediaFormatSpec {
        category: FormatCategory::Image,
        label: "OpenEXR",
        demuxer: "exr_pipe",
        muxer: Some("image2"),
        extensions: &["exr"],
        notes: "High dynamic range linear frame",
    },
    MediaFormatSpec {
        category: FormatCategory::Image,
        label: "HEIF / AVIF",
        demuxer: "mov",
        muxer: Some("avif"),
        extensions: &["avif", "heic", "heif"],
        notes: "ISOBMFF high-efficiency still images",
    },
    MediaFormatSpec {
        category: FormatCategory::Image,
        label: "Netpbm (PPM/PGM/PBM)",
        demuxer: "ppm_pipe",
        muxer: Some("image2"),
        extensions: &["ppm", "pgm", "pbm"],
        notes: "Portable pixmap/graymap/bitmap",
    },
    // Subtitles
    MediaFormatSpec {
        category: FormatCategory::Subtitle,
        label: "SubRip (SRT)",
        demuxer: "srt",
        muxer: Some("srt"),
        extensions: &["srt"],
        notes: "UTF-8 timed caption track",
    },
    MediaFormatSpec {
        category: FormatCategory::Subtitle,
        label: "WebVTT",
        demuxer: "webvtt",
        muxer: Some("webvtt"),
        extensions: &["vtt"],
        notes: "Web Video Text Tracks captions",
    },
    MediaFormatSpec {
        category: FormatCategory::Subtitle,
        label: "ASS / SSA",
        demuxer: "ass",
        muxer: Some("ass"),
        extensions: &["ass", "ssa"],
        notes: "Styled SubStation Alpha captions via libass",
    },
];

pub fn all_extensions() -> Vec<&'static str> {
    let mut out = Vec::new();
    for spec in SUPPORTED_FORMATS {
        out.extend_from_slice(spec.extensions);
    }
    out
}

pub fn extensions_for(category: FormatCategory) -> Vec<&'static str> {
    let mut out = Vec::new();
    for spec in SUPPORTED_FORMATS {
        if spec.category == category {
            out.extend_from_slice(spec.extensions);
        }
    }
    out
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct FormatsListInput {
    #[serde(default)]
    pub category: Option<FormatCategory>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct FormatEntryDto {
    pub category: FormatCategory,
    pub label: String,
    pub demuxer: String,
    pub muxer: Option<String>,
    pub extensions: Vec<String>,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct FormatsListOutput {
    pub total: usize,
    pub formats: Vec<FormatEntryDto>,
    pub all_extensions: Vec<String>,
    pub rejected_manifests: Vec<String>,
}

pub fn list_formats(category: Option<FormatCategory>) -> FormatsListOutput {
    let formats: Vec<FormatEntryDto> = SUPPORTED_FORMATS
        .iter()
        .filter(|spec| category.is_none_or(|c| c == spec.category))
        .map(|spec| FormatEntryDto {
            category: spec.category,
            label: spec.label.to_owned(),
            demuxer: spec.demuxer.to_owned(),
            muxer: spec.muxer.map(str::to_owned),
            extensions: spec.extensions.iter().map(|e| (*e).to_owned()).collect(),
            notes: spec.notes.to_owned(),
        })
        .collect();
    let total = formats.len();
    FormatsListOutput {
        total,
        formats,
        all_extensions: all_extensions().into_iter().map(str::to_owned).collect(),
        rejected_manifests: vec!["m3u".into(), "m3u8".into(), "ffconcat".into(), "mpd".into()],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_covers_all_four_categories_and_rejects_playlists() {
        let all = list_formats(None);
        assert!(all.total >= 30);
        for cat in [
            FormatCategory::Video,
            FormatCategory::Audio,
            FormatCategory::Image,
            FormatCategory::Subtitle,
        ] {
            assert!(!extensions_for(cat).is_empty());
        }
        assert!(all.all_extensions.contains(&"mkv".to_owned()));
        assert!(all.all_extensions.contains(&"webm".to_owned()));
        assert!(all.all_extensions.contains(&"ts".to_owned()));
        assert!(all.all_extensions.contains(&"flac".to_owned()));
        assert!(all.all_extensions.contains(&"webp".to_owned()));
        assert!(all.all_extensions.contains(&"vtt".to_owned()));
        assert!(all.all_extensions.contains(&"ass".to_owned()));
        assert!(!all.all_extensions.contains(&"m3u8".to_owned()));
    }
}
