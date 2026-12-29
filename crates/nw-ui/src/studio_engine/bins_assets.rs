//! Project bins, generated items, video/audio tracks metadata, and export preset catalog.

use super::LabelColor;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GeneratedItemKind {
    Bin,
    SearchBin,
    AdjustmentLayer,
    BarsAndTone,
    BlackVideo,
    ColorMatte,
    CountingLeader,
    TransparentVideo,
    OfflineFile,
}

impl GeneratedItemKind {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Bin => "Bin",
            Self::SearchBin => "Search Bin",
            Self::AdjustmentLayer => "Adjustment Layer",
            Self::BarsAndTone => "Bars and Tone",
            Self::BlackVideo => "Black Video",
            Self::ColorMatte => "Color Matte",
            Self::CountingLeader => "Universal Counting Leader",
            Self::TransparentVideo => "Transparent Video",
            Self::OfflineFile => "Offline File",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ProjectItem {
    pub(crate) id: u32,
    pub(crate) name: String,
    pub(crate) bin: String,
    pub(crate) kind: String,
    pub(crate) label: LabelColor,
    pub(crate) duration_s: f32,
    pub(crate) offline: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TrackMeta {
    pub(crate) name: String,
    pub(crate) locked: bool,
    pub(crate) sync_lock: bool,
    pub(crate) muted_or_hidden: bool,
    pub(crate) solo: bool,
    pub(crate) gain_db: f32,
    pub(crate) pan: f32,
    pub(crate) automation: &'static str,
}

pub(crate) fn default_video_tracks() -> Vec<TrackMeta> {
    vec![
        TrackMeta {
            name: "V1".into(),
            locked: false,
            sync_lock: true,
            muted_or_hidden: false,
            solo: false,
            gain_db: 0.0,
            pan: 0.0,
            automation: "Read",
        },
        TrackMeta {
            name: "V2".into(),
            locked: false,
            sync_lock: true,
            muted_or_hidden: false,
            solo: false,
            gain_db: 0.0,
            pan: 0.0,
            automation: "Read",
        },
        TrackMeta {
            name: "V3".into(),
            locked: false,
            sync_lock: true,
            muted_or_hidden: false,
            solo: false,
            gain_db: 0.0,
            pan: 0.0,
            automation: "Read",
        },
    ]
}

pub(crate) fn default_audio_tracks() -> Vec<TrackMeta> {
    vec![
        TrackMeta {
            name: "A1".into(),
            locked: false,
            sync_lock: true,
            muted_or_hidden: false,
            solo: false,
            gain_db: 0.0,
            pan: 0.0,
            automation: "Read",
        },
        TrackMeta {
            name: "A2".into(),
            locked: false,
            sync_lock: true,
            muted_or_hidden: false,
            solo: false,
            gain_db: 0.0,
            pan: 0.0,
            automation: "Read",
        },
        TrackMeta {
            name: "A3".into(),
            locked: false,
            sync_lock: true,
            muted_or_hidden: false,
            solo: false,
            gain_db: 0.0,
            pan: 0.0,
            automation: "Read",
        },
    ]
}

pub(crate) fn default_project_items() -> Vec<ProjectItem> {
    vec![
        ProjectItem {
            id: 1,
            name: "Ocean_Sunset.mp4".into(),
            bin: "Footage".into(),
            kind: "Movie".into(),
            label: LabelColor::Iris,
            duration_s: 12.0,
            offline: false,
        },
        ProjectItem {
            id: 2,
            name: "Aurora_Timelapse.mp4".into(),
            bin: "Footage".into(),
            kind: "Movie".into(),
            label: LabelColor::Iris,
            duration_s: 10.0,
            offline: false,
        },
        ProjectItem {
            id: 3,
            name: "City_Night_Drive.mp4".into(),
            bin: "Footage".into(),
            kind: "Movie".into(),
            label: LabelColor::Cerulean,
            duration_s: 9.0,
            offline: false,
        },
        ProjectItem {
            id: 4,
            name: "Desert_Dunes.mp4".into(),
            bin: "Footage".into(),
            kind: "Movie".into(),
            label: LabelColor::Mango,
            duration_s: 11.0,
            offline: false,
        },
        ProjectItem {
            id: 5,
            name: "Misty_Forest.mp4".into(),
            bin: "Footage".into(),
            kind: "Movie".into(),
            label: LabelColor::Forest,
            duration_s: 8.5,
            offline: false,
        },
        ProjectItem {
            id: 6,
            name: "Neon_Loop.mov".into(),
            bin: "Footage".into(),
            kind: "Movie".into(),
            label: LabelColor::Magenta,
            duration_s: 10.0,
            offline: false,
        },
        ProjectItem {
            id: 7,
            name: "Ambient_Score.wav".into(),
            bin: "Audio".into(),
            kind: "Audio".into(),
            label: LabelColor::Caribbean,
            duration_s: 26.75,
            offline: false,
        },
        ProjectItem {
            id: 8,
            name: "Main Edit".into(),
            bin: "Sequences".into(),
            kind: "Sequence".into(),
            label: LabelColor::Forest,
            duration_s: 26.75,
            offline: false,
        },
        ProjectItem {
            id: 9,
            name: "Assembly Rough".into(),
            bin: "Sequences".into(),
            kind: "Sequence".into(),
            label: LabelColor::Forest,
            duration_s: 18.0,
            offline: false,
        },
    ]
}

pub(crate) const EXPORT_PRESETS: &[(&str, &str, &str)] = &[
    (
        "Match Source – Adaptive High Bitrate",
        "Match Source",
        "H.264",
    ),
    (
        "Match Source – Adaptive Medium Bitrate",
        "Match Source",
        "H.264",
    ),
    (
        "Match Source – Adaptive Low Bitrate",
        "Match Source",
        "H.264",
    ),
    ("YouTube 1080p Full HD", "Web & Social", "H.264"),
    ("YouTube 2160p 4K Ultra HD", "Web & Social", "H.264"),
    ("Vimeo 1080p Full HD", "Web & Social", "H.264"),
    ("Social Vertical 1080×1920", "Web & Social", "H.264"),
    ("HEVC 1080p 10-bit", "Web & Social", "HEVC"),
    ("HEVC 2160p 4K HDR", "Web & Social", "HEVC"),
    ("AV1 Web Stream 1080p", "Web & Social", "AV1"),
    ("ProRes 422 Proxy", "Broadcast", "ProRes"),
    ("ProRes 422 LT", "Broadcast", "ProRes"),
    ("ProRes 422", "Broadcast", "ProRes"),
    ("ProRes 422 HQ", "Broadcast", "ProRes"),
    ("ProRes 4444", "Broadcast", "ProRes"),
    ("DNxHR LB", "Broadcast", "DNxHR"),
    ("DNxHR SQ", "Broadcast", "DNxHR"),
    ("DNxHR HQ", "Broadcast", "DNxHR"),
    ("DNxHR HQX 10-bit", "Broadcast", "DNxHR"),
    ("MXF OP1a Broadcast", "Broadcast", "MXF"),
    ("Animated GIF High", "Animated GIF", "GIF"),
    ("PNG Image Sequence", "Image Sequence", "PNG"),
    ("TIFF Image Sequence", "Image Sequence", "TIFF"),
    ("JPEG Image Sequence", "Image Sequence", "JPEG"),
    ("BMP Image Sequence", "Image Sequence", "BMP"),
    ("WAV 48kHz 24-bit", "Audio Only", "WAV"),
    ("WAV 48kHz 16-bit", "Audio Only", "WAV"),
    ("AIFF 48kHz Stereo", "Audio Only", "AIFF"),
    ("AAC 320 kbps Stereo", "Audio Only", "AAC"),
    ("MP3 320 kbps High", "Audio Only", "MP3"),
    ("FLAC Lossless Stereo", "Audio Only", "FLAC"),
];
