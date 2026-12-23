//! Persistent state model for the editorial, visual, color, graphics, masks,
//! multicam, proxy, capture, and timeline mandate slice.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AssetRecord {
    pub id: String,
    pub name: String,
    pub path: Option<String>,
    pub bin_id: Option<String>,
    pub label: Option<String>,
    pub kind: String,
    pub offline: bool,
    pub available: bool,
    pub start_timecode: String,
    pub frame_rate: f64,
    pub tape_name: Option<String>,
    pub poster_time: f64,
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    pub color_space: String,
    pub pixel_aspect: f64,
    pub audio_channels: u32,
    pub audio_layout: String,
    pub source_channel_maps: Vec<u32>,
    pub proxy_id: Option<String>,
    pub metadata: BTreeMap<String, String>,
    pub generator_color: Option<String>,
    pub probe_revision: u64,
    pub referenced: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SubclipRecord {
    pub id: String,
    pub asset_id: String,
    pub name: String,
    pub in_time: f64,
    pub out_time: f64,
    pub restrict_trims: bool,
    pub converted_to_master: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LutRecord {
    pub id: String,
    pub name: String,
    pub format: String,
    pub input_domain: String,
    pub source_asset_id: Option<String>,
    pub content_hash: String,
    pub builtin: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ColorChain {
    pub clip_id: String,
    pub input_lut_id: Option<String>,
    pub creative_lut_id: Option<String>,
    pub output_lut_id: Option<String>,
    pub input_domain: String,
    pub exposure: f64,
    pub contrast: f64,
    pub saturation: f64,
    pub temperature_kelvin: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ColorSpaceInfo {
    pub id: String,
    pub label: String,
    pub primaries: String,
    pub transfer: String,
    pub matrix: String,
    pub range: String,
    pub hdr: bool,
    pub usage: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FontRecord {
    pub family: String,
    pub style: String,
    pub bundled: bool,
    pub available: bool,
    pub license: String,
    pub scripts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TextSpanStyle {
    pub start: usize,
    pub end: usize,
    pub font_family: Option<String>,
    pub font_size: Option<f64>,
    pub color: Option<String>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GraphicLayer {
    pub id: String,
    pub graphic_id: String,
    pub kind: String,
    pub orientation: String,
    pub layout_type: String,
    pub text: String,
    pub font_family: String,
    pub font_size: f64,
    pub color: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub z_index: i32,
    pub wrap_policy: String,
    pub spans: Vec<TextSpanStyle>,
    pub constraints: BTreeMap<String, Value>,
    pub controls: BTreeMap<String, Value>,
    pub roll_config: Option<Value>,
    pub time_regions: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GraphicTemplate {
    pub id: String,
    pub name: String,
    pub source_graphic_id: Option<String>,
    pub exposed_controls: Vec<String>,
    pub required_fonts: Vec<String>,
    pub default_duration: f64,
    pub layers: Vec<GraphicLayer>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MaskVertex {
    pub id: String,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MaskRecord {
    pub id: String,
    pub target_id: String,
    pub shape: String,
    pub mode: String,
    pub feather: f64,
    pub expansion: f64,
    pub inverted: bool,
    pub vertices: Vec<MaskVertex>,
    pub roundness: f64,
    pub track_keyframes: Vec<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MulticamAngle {
    pub id: String,
    pub name: String,
    pub asset_id: String,
    pub offset: f64,
    pub enabled: bool,
    pub order: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MulticamPass {
    pub id: String,
    pub sequence_id: String,
    pub clip_ids: Vec<String>,
    pub start_time: f64,
    pub base_revision: u64,
    pub audio_policy: String,
    pub decisions: Vec<Value>,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MulticamGroup {
    pub id: String,
    pub name: String,
    pub sync_method: String,
    pub audio_policy: String,
    pub active_angle_id: Option<String>,
    pub angles: Vec<MulticamAngle>,
    pub flattened: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ClipRecord {
    pub id: String,
    pub sequence_id: String,
    pub track_id: String,
    pub asset_id: String,
    pub name: String,
    pub start: f64,
    pub duration: f64,
    pub source_in: f64,
    pub speed: f64,
    pub reverse: bool,
    pub interpolation: String,
    pub field_dominance: String,
    pub field_processing: String,
    pub geometry_mode: String,
    pub hold_enabled: bool,
    pub hold_source_time: Option<f64>,
    pub hold_effect_time: bool,
    pub multicam_id: Option<String>,
    pub multicam_enabled: bool,
    pub active_angle_id: Option<String>,
    pub group_id: Option<String>,
    pub link_id: Option<String>,
    pub label: Option<String>,
    pub attributes: BTreeMap<String, Value>,
    pub effects: Vec<String>,
    pub position_x: f64,
    pub position_y: f64,
    pub default_duration: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SequenceRecord {
    pub id: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub frame_rate: f64,
    pub sample_rate: u32,
    pub working_space: String,
    pub tone_map: String,
    pub output_policy: String,
    pub ripple_markers: bool,
    pub track_ids: Vec<String>,
    pub nested_from: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TrackRecord {
    pub id: String,
    pub sequence_id: String,
    pub kind: String,
    pub name: String,
    pub index: usize,
    pub channel_layout: String,
    pub locked: bool,
    pub muted: bool,
    pub solo: bool,
    pub sync_lock: bool,
    pub enabled: bool,
    pub output_bus: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MarkerRecord {
    pub id: String,
    pub scope: String,
    pub target_id: String,
    pub time: f64,
    pub duration: f64,
    pub name: String,
    pub comment: String,
    pub color: String,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TransitionRecord {
    pub id: String,
    pub sequence_id: String,
    pub media_kind: String,
    pub capability_id: String,
    pub left_clip_id: Option<String>,
    pub right_clip_id: Option<String>,
    pub duration: f64,
    pub alignment: String,
    pub parameters: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DefaultTransition {
    pub media_kind: String,
    pub capability_id: String,
    pub duration: f64,
    pub parameters: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProxyRecord {
    pub asset_id: String,
    pub proxy_path: String,
    pub preset_id: String,
    pub width: u32,
    pub height: u32,
    pub attached: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CaptureSettings {
    pub profile_id: String,
    pub device_id: String,
    pub channel: u32,
    pub sample_rate: u32,
    pub name: String,
    pub preroll: f64,
    pub postroll: f64,
    pub cue_policy: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CaptureSession {
    pub id: String,
    pub project_id: String,
    pub sequence_id: String,
    pub track_id: String,
    pub record_point: f64,
    pub preroll: f64,
    pub active: bool,
    pub synced_offset: f64,
    pub stopped_at: Option<f64>,
    pub committed_asset_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PreviewSettings {
    pub playback_scale: String,
    pub paused_scale: String,
    pub max_width: u32,
    pub max_height: u32,
    pub use_proxies: bool,
    pub source_playing: bool,
    pub generation: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PreviewCacheSpan {
    pub id: String,
    pub sequence_id: String,
    pub start: f64,
    pub end: f64,
    pub kind: String,
    pub leased: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct SourceMarks {
    pub in_time: Option<f64>,
    pub out_time: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EditorialVisualState {
    pub revision: u64,
    pub next_seq: u64,
    pub assets: BTreeMap<String, AssetRecord>,
    pub subclips: BTreeMap<String, SubclipRecord>,
    pub luts: BTreeMap<String, LutRecord>,
    pub color_chains: BTreeMap<String, ColorChain>,
    pub color_spaces: Vec<ColorSpaceInfo>,
    pub fonts: Vec<FontRecord>,
    pub graphic_layers: BTreeMap<String, GraphicLayer>,
    pub graphic_templates: BTreeMap<String, GraphicTemplate>,
    pub masks: BTreeMap<String, MaskRecord>,
    pub multicam_groups: BTreeMap<String, MulticamGroup>,
    pub multicam_passes: BTreeMap<String, MulticamPass>,
    pub clips: BTreeMap<String, ClipRecord>,
    pub clip_clipboard: BTreeMap<String, Vec<ClipRecord>>,
    pub clip_groups: BTreeMap<String, Vec<String>>,
    pub clip_links: BTreeMap<String, Vec<String>>,
    pub sequences: BTreeMap<String, SequenceRecord>,
    pub tracks: BTreeMap<String, TrackRecord>,
    pub markers: BTreeMap<String, MarkerRecord>,
    pub transitions: BTreeMap<String, TransitionRecord>,
    pub default_transitions: BTreeMap<String, DefaultTransition>,
    pub source_marks: BTreeMap<String, SourceMarks>,
    pub proxies: BTreeMap<String, ProxyRecord>,
    pub capture_settings: CaptureSettings,
    pub capture_sessions: BTreeMap<String, CaptureSession>,
    pub preview_settings: PreviewSettings,
    pub preview_cache: BTreeMap<String, PreviewCacheSpan>,
}

impl Default for EditorialVisualState {
    fn default() -> Self {
        let color_spaces = vec![
            ColorSpaceInfo {
                id: "rec709".into(),
                label: "Rec.709".into(),
                primaries: "bt709".into(),
                transfer: "bt709".into(),
                matrix: "bt709".into(),
                range: "tv".into(),
                hdr: false,
                usage: "sdr_video".into(),
            },
            ColorSpaceInfo {
                id: "rec2020_pq".into(),
                label: "Rec.2020 PQ (HDR10)".into(),
                primaries: "bt2020".into(),
                transfer: "smpte2084".into(),
                matrix: "bt2020nc".into(),
                range: "tv".into(),
                hdr: true,
                usage: "hdr_video".into(),
            },
            ColorSpaceInfo {
                id: "rec2020_hlg".into(),
                label: "Rec.2020 HLG".into(),
                primaries: "bt2020".into(),
                transfer: "arib-std-b67".into(),
                matrix: "bt2020nc".into(),
                range: "tv".into(),
                hdr: true,
                usage: "hdr_video".into(),
            },
            ColorSpaceInfo {
                id: "srgb".into(),
                label: "sRGB".into(),
                primaries: "bt709".into(),
                transfer: "iec61966-2-1".into(),
                matrix: "gbr".into(),
                range: "pc".into(),
                hdr: false,
                usage: "graphics_web".into(),
            },
            ColorSpaceInfo {
                id: "display_p3".into(),
                label: "Display P3".into(),
                primaries: "smpte432".into(),
                transfer: "iec61966-2-1".into(),
                matrix: "gbr".into(),
                range: "pc".into(),
                hdr: false,
                usage: "wide_gamut_display".into(),
            },
        ];

        let fonts = vec![
            FontRecord {
                family: "Vazirmatn".into(),
                style: "Regular".into(),
                bundled: true,
                available: true,
                license: "OFL-1.1".into(),
                scripts: vec!["Arab".into(), "Latn".into(), "fa".into()],
            },
            FontRecord {
                family: "DejaVu Sans".into(),
                style: "Regular".into(),
                bundled: true,
                available: true,
                license: "Bitstream-Vera".into(),
                scripts: vec!["Latn".into(), "Cyrl".into(), "Grek".into()],
            },
        ];

        let mut default_transitions = BTreeMap::new();
        default_transitions.insert(
            "video".into(),
            DefaultTransition {
                media_kind: "video".into(),
                capability_id: "nw.transition.cross_dissolve".into(),
                duration: 1.0,
                parameters: BTreeMap::new(),
            },
        );
        default_transitions.insert(
            "audio".into(),
            DefaultTransition {
                media_kind: "audio".into(),
                capability_id: "nw.audio.transition.constant_power".into(),
                duration: 0.5,
                parameters: BTreeMap::new(),
            },
        );

        Self {
            revision: 0,
            next_seq: 1,
            assets: BTreeMap::new(),
            subclips: BTreeMap::new(),
            luts: BTreeMap::new(),
            color_chains: BTreeMap::new(),
            color_spaces,
            fonts,
            graphic_layers: BTreeMap::new(),
            graphic_templates: BTreeMap::new(),
            masks: BTreeMap::new(),
            multicam_groups: BTreeMap::new(),
            multicam_passes: BTreeMap::new(),
            clips: BTreeMap::new(),
            clip_clipboard: BTreeMap::new(),
            clip_groups: BTreeMap::new(),
            clip_links: BTreeMap::new(),
            sequences: BTreeMap::new(),
            tracks: BTreeMap::new(),
            markers: BTreeMap::new(),
            transitions: BTreeMap::new(),
            default_transitions,
            source_marks: BTreeMap::new(),
            proxies: BTreeMap::new(),
            capture_settings: CaptureSettings {
                profile_id: "default".into(),
                device_id: "system_default_mic".into(),
                channel: 1,
                sample_rate: 48_000,
                name: "Voiceover".into(),
                preroll: 2.0,
                postroll: 1.0,
                cue_policy: "visual_countdown".into(),
            },
            capture_sessions: BTreeMap::new(),
            preview_settings: PreviewSettings {
                playback_scale: "1/2".into(),
                paused_scale: "1/1".into(),
                max_width: 1920,
                max_height: 1080,
                use_proxies: false,
                source_playing: false,
                generation: 0,
            },
            preview_cache: BTreeMap::new(),
        }
    }
}
