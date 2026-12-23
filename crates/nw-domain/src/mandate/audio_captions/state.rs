//! Typed state and domain models for Wave 2B audio, mixer, automation,
//! keyframes, captions, transcripts, narration, remix, and component state.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Default lower/upper gain bounds in dB for mixer faders and clip volume.
pub const MIN_GAIN_DB: f64 = -96.0;
pub const MAX_GAIN_DB: f64 = 15.0;
pub const MIN_PAN: f64 = -1.0;
pub const MAX_PAN: f64 = 1.0;
pub const MIN_LUFS: f64 = -70.0;
pub const MAX_LUFS: f64 = -5.0;
pub const MIN_DBFS: f64 = -60.0;
pub const MAX_DBFS: f64 = 0.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutomationMode {
    #[default]
    Off,
    Read,
    Latch,
    Touch,
    Write,
}

impl AutomationMode {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "off" => Some(Self::Off),
            "read" => Some(Self::Read),
            "latch" => Some(Self::Latch),
            "touch" => Some(Self::Touch),
            "write" => Some(Self::Write),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bus {
    pub id: String,
    pub sequence_id: String,
    pub name: String,
    pub channel_layout: String,
    pub output_id: String,
    pub gain_db: f64,
    pub pan: f64,
    pub mute: bool,
    pub solo: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Strip {
    pub id: String,
    pub sequence_id: String,
    pub name: String,
    pub routing_output_id: String,
    pub automation_mode: AutomationMode,
    pub gain_db: f64,
    pub pan: f64,
    pub mute: bool,
    pub solo: bool,
    pub record_arm: bool,
    pub channel_layout: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendRoute {
    pub id: String,
    pub source_strip_id: String,
    pub target_bus_id: String,
    pub pre_fader: bool,
    pub gain_db: f64,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutomationPoint {
    pub id: String,
    pub target_id: String,
    pub parameter: String,
    pub time_ms: u64,
    pub value: f64,
    pub interpolation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveGesture {
    pub gesture_id: String,
    pub target_id: String,
    pub parameter: String,
    pub start_time_ms: u64,
    pub previous_points: Vec<AutomationPoint>,
    pub staged_points: Vec<AutomationPoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutomationPass {
    pub pass_id: String,
    pub sequence_id: String,
    pub target_ids: Vec<String>,
    pub start_time_ms: u64,
    pub staged_points: Vec<AutomationPoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Keyframe {
    pub id: String,
    pub target_id: String,
    pub parameter: String,
    pub time_ms: u64,
    pub value: f64,
    pub interpolation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_tangent: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub out_tangent: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioProfile {
    pub id: String,
    pub name: String,
    pub role: String,
    pub version: u32,
    pub builtin: bool,
    pub settings: Value,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ClipAudioState {
    pub clip_id: String,
    pub gain_db: f64,
    pub role: Option<String>,
    pub profile_id: Option<String>,
    pub profile_settings: Value,
    pub profile_owned_effects: Vec<String>,
    pub user_effects: Vec<String>,
    pub automation_mode: AutomationMode,
    pub duration_ms: u64,
    pub measured_lufs: Option<f64>,
    pub measured_peak_dbfs: Option<f64>,
    pub channel_layout: String,
}

impl ClipAudioState {
    pub fn ensure(clip_id: &str) -> Self {
        Self {
            clip_id: clip_id.to_owned(),
            gain_db: 0.0,
            role: None,
            profile_id: None,
            profile_settings: json!({}),
            profile_owned_effects: Vec::new(),
            user_effects: Vec::new(),
            automation_mode: AutomationMode::Read,
            duration_ms: 10_000,
            measured_lufs: None,
            measured_peak_dbfs: None,
            channel_layout: "stereo".to_owned(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemixSnapshot {
    pub original_state_id: String,
    pub clip_id: String,
    pub original_duration_ms: u64,
    pub original_segments: Vec<RemixSegment>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemixSegment {
    pub index: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub variation: String,
    pub crossfade_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemixPlan {
    pub clip_id: String,
    pub target_duration_ms: u64,
    pub original_duration_ms: u64,
    pub original_state_id: String,
    pub beat_grid_source: String,
    pub segments: Vec<RemixSegment>,
    pub constraints: Value,
    pub status: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptionStyle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_size: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alignment: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position_x: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position_y: Option<i32>,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    pub rtl: bool,
}

impl CaptionStyle {
    pub fn apply_patch(&mut self, patch: &Value) {
        if let Some(v) = patch.get("font_family").and_then(Value::as_str) {
            self.font_family = Some(v.to_owned());
        }
        if let Some(v) = patch.get("font_size").and_then(Value::as_u64) {
            self.font_size = Some(v.clamp(6, 200) as u32);
        }
        if let Some(v) = patch.get("color").and_then(Value::as_str) {
            self.color = Some(v.to_owned());
        }
        if let Some(v) = patch.get("background").and_then(Value::as_str) {
            self.background = Some(v.to_owned());
        }
        if let Some(v) = patch.get("alignment").and_then(Value::as_str) {
            self.alignment = Some(v.to_owned());
        }
        if let Some(v) = patch.get("position_x").and_then(Value::as_i64) {
            self.position_x = Some(v.clamp(-4000, 4000) as i32);
        }
        if let Some(v) = patch.get("position_y").and_then(Value::as_i64) {
            self.position_y = Some(v.clamp(-4000, 4000) as i32);
        }
        if let Some(v) = patch.get("bold").and_then(Value::as_bool) {
            self.bold = v;
        }
        if let Some(v) = patch.get("italic").and_then(Value::as_bool) {
            self.italic = v;
        }
        if let Some(v) = patch.get("rtl").and_then(Value::as_bool) {
            self.rtl = v;
        }
    }

    pub fn has_visual_styling(&self) -> bool {
        self.font_family.is_some()
            || self.font_size.is_some()
            || self.color.is_some()
            || self.background.is_some()
            || self.alignment.is_some()
            || self.position_x.is_some()
            || self.position_y.is_some()
            || self.bold
            || self.italic
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaptionTrack {
    pub id: String,
    pub sequence_id: String,
    pub name: String,
    pub language: String,
    pub format: String,
    pub style: CaptionStyle,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaptionCue {
    pub id: String,
    pub track_id: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    pub language: String,
    pub style: CaptionStyle,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscriptWord {
    pub text: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub confidence: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscriptSegment {
    pub id: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub speaker_id: Option<String>,
    pub text: String,
    #[serde(default)]
    pub words: Vec<TranscriptWord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Speaker {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Transcript {
    pub id: String,
    pub source_id: Option<String>,
    pub language: String,
    pub source_time_mapping: String,
    pub timing_granularity: String,
    pub allow_overlap: bool,
    pub segments: Vec<TranscriptSegment>,
    pub speakers: BTreeMap<String, Speaker>,
    pub provenance: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NarrationPlan {
    pub id: String,
    pub project_id: String,
    pub sequence_id: String,
    pub track_id: String,
    pub at_ms: u64,
    pub text: String,
    pub provider_id: String,
    pub voice_id: String,
    pub rate: f64,
    pub collision_policy: String,
    pub estimated_duration_ms: u64,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination_grant: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_profile: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComponentEntry {
    pub id: String,
    pub name: String,
    pub category: String,
    pub provider_id: String,
    pub installed: bool,
    pub available_locally: bool,
    pub license: String,
    pub size_bytes: u64,
    pub expected_sha256: Option<String>,
    pub capabilities: Vec<String>,
    pub limitation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioCaptionsState {
    pub revision: u64,
    pub next_id: u64,
    pub buses: BTreeMap<String, Bus>,
    pub strips: BTreeMap<String, Strip>,
    pub sends: BTreeMap<String, SendRoute>,
    pub mixer_controls: BTreeMap<String, Value>,
    pub automation_mode: AutomationMode,
    pub automation_points: Vec<AutomationPoint>,
    pub recording_active: bool,
    pub active_gestures: BTreeMap<String, ActiveGesture>,
    pub active_passes: BTreeMap<String, AutomationPass>,
    pub keyframes: Vec<Keyframe>,
    pub audio_profiles: BTreeMap<String, AudioProfile>,
    pub clip_audio: BTreeMap<String, ClipAudioState>,
    pub remix_plans: BTreeMap<String, RemixPlan>,
    pub remix_snapshots: BTreeMap<String, RemixSnapshot>,
    pub caption_tracks: BTreeMap<String, CaptionTrack>,
    pub captions: BTreeMap<String, CaptionCue>,
    pub transcripts: BTreeMap<String, Transcript>,
    pub narration_plans: BTreeMap<String, NarrationPlan>,
    pub components: BTreeMap<String, ComponentEntry>,
}

impl Default for AudioCaptionsState {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioCaptionsState {
    pub fn new() -> Self {
        let mut buses = BTreeMap::new();
        buses.insert(
            "master".to_owned(),
            Bus {
                id: "master".to_owned(),
                sequence_id: "default".to_owned(),
                name: "Master".to_owned(),
                channel_layout: "stereo".to_owned(),
                output_id: "output".to_owned(),
                gain_db: 0.0,
                pan: 0.0,
                mute: false,
                solo: false,
            },
        );
        Self {
            revision: 1,
            next_id: 1,
            buses,
            strips: BTreeMap::new(),
            sends: BTreeMap::new(),
            mixer_controls: BTreeMap::new(),
            automation_mode: AutomationMode::Read,
            automation_points: Vec::new(),
            recording_active: false,
            active_gestures: BTreeMap::new(),
            active_passes: BTreeMap::new(),
            keyframes: Vec::new(),
            audio_profiles: default_profiles(),
            clip_audio: BTreeMap::new(),
            remix_plans: BTreeMap::new(),
            remix_snapshots: BTreeMap::new(),
            caption_tracks: BTreeMap::new(),
            captions: BTreeMap::new(),
            transcripts: BTreeMap::new(),
            narration_plans: BTreeMap::new(),
            components: default_components(),
        }
    }

    pub fn alloc_id(&mut self, prefix: &str) -> String {
        let id = format!("{prefix}_{}", self.next_id);
        self.next_id += 1;
        id
    }

    pub fn bump_revision(&mut self) -> u64 {
        self.revision += 1;
        self.revision
    }
}

fn default_profiles() -> BTreeMap<String, AudioProfile> {
    let presets = [
        (
            "profile.dialogue.default",
            "Dialogue Clean",
            "dialogue",
            json!({"target_lufs": -16.0, "high_pass_hz": 80.0, "de_ess": true}),
        ),
        (
            "profile.music.default",
            "Music Balanced",
            "music",
            json!({"target_lufs": -18.0, "duck_sensitivity": 0.6}),
        ),
        (
            "profile.sfx.default",
            "SFX Punch",
            "sfx",
            json!({"target_lufs": -14.0, "limiter_peak_dbfs": -1.0}),
        ),
        (
            "profile.ambience.default",
            "Ambience Bed",
            "ambience",
            json!({"target_lufs": -26.0, "stereo_width": 1.0}),
        ),
    ];
    presets
        .into_iter()
        .map(|(id, name, role, settings)| {
            (
                id.to_owned(),
                AudioProfile {
                    id: id.to_owned(),
                    name: name.to_owned(),
                    role: role.to_owned(),
                    version: 1,
                    builtin: true,
                    settings,
                },
            )
        })
        .collect()
}

/// Truthful component inventory reflecting actual FFmpeg 9.1 surface availability.
fn default_components() -> BTreeMap<String, ComponentEntry> {
    let entries = [
        ComponentEntry {
            id: "ffmpeg".to_owned(),
            name: "FFmpeg Media Runtime".to_owned(),
            category: "media_runtime".to_owned(),
            provider_id: "ffmpeg".to_owned(),
            installed: true,
            available_locally: true,
            license: "GPL-3.0-or-later".to_owned(),
            size_bytes: 0,
            expected_sha256: None,
            capabilities: vec![
                "audio_mix".to_owned(),
                "loudnorm".to_owned(),
                "sidechaincompress".to_owned(),
                "subtitles_extract".to_owned(),
            ],
            limitation: "Host-installed FFmpeg binary; filter availability probed at runtime."
                .to_owned(),
        },
        ComponentEntry {
            id: "ffprobe".to_owned(),
            name: "FFprobe Stream Inspector".to_owned(),
            category: "media_runtime".to_owned(),
            provider_id: "ffmpeg".to_owned(),
            installed: true,
            available_locally: true,
            license: "GPL-3.0-or-later".to_owned(),
            size_bytes: 0,
            expected_sha256: None,
            capabilities: vec!["stream_probe".to_owned(), "duration_probe".to_owned()],
            limitation: "Host-installed FFprobe binary; codec metadata depends on container."
                .to_owned(),
        },
        ComponentEntry {
            id: "libass".to_owned(),
            name: "libass Subtitle Renderer".to_owned(),
            category: "subtitles".to_owned(),
            provider_id: "ffmpeg".to_owned(),
            installed: true,
            available_locally: true,
            license: "ISC".to_owned(),
            size_bytes: 0,
            expected_sha256: None,
            capabilities: vec!["ass_burn".to_owned(), "srt_burn".to_owned()],
            limitation: "Broadcast CEA-608/708 roll-up features are not guaranteed.".to_owned(),
        },
        ComponentEntry {
            id: "flite".to_owned(),
            name: "FFmpeg flite Synthesizer".to_owned(),
            category: "tts".to_owned(),
            provider_id: "ffmpeg-flite".to_owned(),
            installed: true,
            available_locally: true,
            license: "BSD-like".to_owned(),
            size_bytes: 0,
            expected_sha256: None,
            capabilities: vec!["tts_en_us_basic".to_owned()],
            limitation: "Basic English synthesis only; not equivalent to Kokoro-82M neural voices."
                .to_owned(),
        },
        ComponentEntry {
            id: "whisper".to_owned(),
            name: "Whisper ASR Model Pack".to_owned(),
            category: "asr".to_owned(),
            provider_id: "ffmpeg-whisper".to_owned(),
            installed: false,
            available_locally: false,
            license: "MIT".to_owned(),
            size_bytes: 148_000_000,
            expected_sha256: None,
            capabilities: vec!["segment_asr".to_owned()],
            limitation: "FFmpeg whisper filter alone does not prove word alignment or diarization; manual transcript import remains available."
                .to_owned(),
        },
    ];
    entries.into_iter().map(|e| (e.id.clone(), e)).collect()
}
