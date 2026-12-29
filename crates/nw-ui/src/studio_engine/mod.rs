//! Real mutable studio editing state powering all menus, dialogs, panels, undo/redo,
//! live color grading, video scopes, graphics layers, captions, and FFmpeg filter lowering.

pub(crate) mod bins_assets;
pub(crate) mod clip_ops;
pub(crate) mod clipboard;
pub(crate) mod color_grade;
pub(crate) mod graphics_captions;
pub(crate) mod history;

use eframe::egui::Color32;

pub(crate) use bins_assets::{GeneratedItemKind, ProjectItem, TrackMeta};
pub(crate) use color_grade::{ColorGrade, ScopesSnapshot};
pub(crate) use graphics_captions::{CaptionSegment, GraphicsKind, GraphicsLayer, TranscriptCue};
pub(crate) use history::HistoryStack;

/// 16 studio label colors matching the audited `Edit > Label` submenu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LabelColor {
    Violet,
    #[default]
    Iris,
    Caribbean,
    Lavender,
    Cerulean,
    Forest,
    Rose,
    Mango,
    Purple,
    Blue,
    Teal,
    Magenta,
    Tan,
    Green,
    Brown,
    Yellow,
}

impl LabelColor {
    pub(crate) const ALL: [Self; 16] = [
        Self::Violet,
        Self::Iris,
        Self::Caribbean,
        Self::Lavender,
        Self::Cerulean,
        Self::Forest,
        Self::Rose,
        Self::Mango,
        Self::Purple,
        Self::Blue,
        Self::Teal,
        Self::Magenta,
        Self::Tan,
        Self::Green,
        Self::Brown,
        Self::Yellow,
    ];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Violet => "Violet",
            Self::Iris => "Iris",
            Self::Caribbean => "Caribbean",
            Self::Lavender => "Lavender",
            Self::Cerulean => "Cerulean",
            Self::Forest => "Forest",
            Self::Rose => "Rose",
            Self::Mango => "Mango",
            Self::Purple => "Purple",
            Self::Blue => "Blue",
            Self::Teal => "Teal",
            Self::Magenta => "Magenta",
            Self::Tan => "Tan",
            Self::Green => "Green",
            Self::Brown => "Brown",
            Self::Yellow => "Yellow",
        }
    }

    pub(crate) const fn color(self) -> Color32 {
        match self {
            Self::Violet => Color32::from_rgb(0x7c, 0x4d, 0xff),
            Self::Iris => Color32::from_rgb(0x3a, 0x7b, 0xd5),
            Self::Caribbean => Color32::from_rgb(0x26, 0xa6, 0x9a),
            Self::Lavender => Color32::from_rgb(0xab, 0x47, 0xbc),
            Self::Cerulean => Color32::from_rgb(0x29, 0xb6, 0xf6),
            Self::Forest => Color32::from_rgb(0x55, 0x8b, 0x2f),
            Self::Rose => Color32::from_rgb(0xec, 0x40, 0x7a),
            Self::Mango => Color32::from_rgb(0xff, 0x8f, 0x00),
            Self::Purple => Color32::from_rgb(0x8e, 0x24, 0xaa),
            Self::Blue => Color32::from_rgb(0x1e, 0x88, 0xe5),
            Self::Teal => Color32::from_rgb(0x00, 0x89, 0x7b),
            Self::Magenta => Color32::from_rgb(0xd8, 0x1b, 0x60),
            Self::Tan => Color32::from_rgb(0xc6, 0xa4, 0x7e),
            Self::Green => Color32::from_rgb(0x43, 0xa0, 0x47),
            Self::Brown => Color32::from_rgb(0x79, 0x55, 0x48),
            Self::Yellow => Color32::from_rgb(0xfd, 0xd8, 0x35),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    Add,
}

impl BlendMode {
    pub(crate) const ALL: [Self; 7] = [
        Self::Normal,
        Self::Multiply,
        Self::Screen,
        Self::Overlay,
        Self::Darken,
        Self::Lighten,
        Self::Add,
    ];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Multiply => "Multiply",
            Self::Screen => "Screen",
            Self::Overlay => "Overlay",
            Self::Darken => "Darken",
            Self::Lighten => "Lighten",
            Self::Add => "Add",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TimeInterpolation {
    #[default]
    FrameSampling,
    FrameBlending,
    OpticalFlow,
}

impl TimeInterpolation {
    pub(crate) const ALL: [Self; 3] = [Self::FrameSampling, Self::FrameBlending, Self::OpticalFlow];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::FrameSampling => "Frame Sampling",
            Self::FrameBlending => "Frame Blending",
            Self::OpticalFlow => "Optical Flow",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DisplayMode {
    #[default]
    Composite,
    Alpha,
    Red,
    Green,
    Blue,
    MultiCamera,
    AudioWaveform,
    Comparison,
    SplitWaveform,
}

impl DisplayMode {
    pub(crate) const ALL: [Self; 9] = [
        Self::Composite,
        Self::Alpha,
        Self::Red,
        Self::Green,
        Self::Blue,
        Self::MultiCamera,
        Self::AudioWaveform,
        Self::Comparison,
        Self::SplitWaveform,
    ];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Composite => "Composite Video",
            Self::Alpha => "Alpha",
            Self::Red => "Red",
            Self::Green => "Green",
            Self::Blue => "Blue",
            Self::MultiCamera => "Multi-Camera",
            Self::AudioWaveform => "Audio Waveform",
            Self::Comparison => "Comparison View",
            Self::SplitWaveform => "Video and Audio Waveform Split",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ScopeMode {
    #[default]
    RgbParade,
    Waveform,
    Histogram,
    Vectorscope,
}

impl ScopeMode {
    pub(crate) const ALL: [Self; 4] = [
        Self::RgbParade,
        Self::Waveform,
        Self::Histogram,
        Self::Vectorscope,
    ];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::RgbParade => "Parade (RGB)",
            Self::Waveform => "Waveform (Luma)",
            Self::Histogram => "Histogram",
            Self::Vectorscope => "Vectorscope YUV",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AppliedEffect {
    pub(crate) name: String,
    pub(crate) enabled: bool,
    pub(crate) is_transition: bool,
    pub(crate) intensity: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ClipProps {
    pub(crate) enabled: bool,
    pub(crate) linked: bool,
    pub(crate) grouped: bool,
    pub(crate) offline: bool,
    pub(crate) label: LabelColor,
    pub(crate) pos_x: f32,
    pub(crate) pos_y: f32,
    pub(crate) scale: f32,
    pub(crate) uniform_scale: bool,
    pub(crate) scale_width: f32,
    pub(crate) rotation: f32,
    pub(crate) anchor_x: f32,
    pub(crate) anchor_y: f32,
    pub(crate) opacity: f32,
    pub(crate) blend: BlendMode,
    pub(crate) speed_pct: f32,
    pub(crate) reverse: bool,
    pub(crate) maintain_pitch: bool,
    pub(crate) time_interp: TimeInterpolation,
    pub(crate) gain_db: f32,
    pub(crate) pan: f32,
    pub(crate) color_grade_attached: bool,
    pub(crate) grade: ColorGrade,
    pub(crate) effects: Vec<AppliedEffect>,
    pub(crate) notes: String,
    pub(crate) subclip_name: Option<String>,
}

impl Default for ClipProps {
    fn default() -> Self {
        Self {
            enabled: true,
            linked: true,
            grouped: false,
            offline: false,
            label: LabelColor::Iris,
            pos_x: 960.0,
            pos_y: 540.0,
            scale: 100.0,
            uniform_scale: true,
            scale_width: 100.0,
            rotation: 0.0,
            anchor_x: 960.0,
            anchor_y: 540.0,
            opacity: 100.0,
            blend: BlendMode::Normal,
            speed_pct: 100.0,
            reverse: false,
            maintain_pitch: false,
            time_interp: TimeInterpolation::FrameSampling,
            gain_db: 0.0,
            pan: 0.0,
            color_grade_attached: false,
            grade: ColorGrade::default(),
            effects: Vec::new(),
            notes: String::new(),
            subclip_name: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StudioMarker {
    pub(crate) id: u32,
    pub(crate) frame: i64,
    pub(crate) duration_frames: i64,
    pub(crate) name: String,
    pub(crate) comment: String,
    pub(crate) color: Color32,
    pub(crate) kind: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SequenceSettingsState {
    pub(crate) name: String,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) fps: f64,
    pub(crate) sample_rate: u32,
    pub(crate) channels: u16,
    pub(crate) color_space: String,
    pub(crate) linear_color: bool,
    pub(crate) max_bit_depth: bool,
    pub(crate) max_render_quality: bool,
    pub(crate) preview_codec: String,
}

impl Default for SequenceSettingsState {
    fn default() -> Self {
        Self {
            name: "Main Edit".into(),
            width: 1920,
            height: 1080,
            fps: 23.976,
            sample_rate: 48_000,
            channels: 2,
            color_space: "Rec. 709".into(),
            linear_color: true,
            max_bit_depth: false,
            max_render_quality: false,
            preview_codec: "ProRes 422".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SnapshotPayload {
    pub(crate) selected_ids: Vec<u32>,
    pub(crate) props: std::collections::BTreeMap<u32, ClipProps>,
    pub(crate) markers: Vec<StudioMarker>,
    pub(crate) layers: Vec<GraphicsLayer>,
    pub(crate) selected_layer: Option<u32>,
    pub(crate) captions: Vec<CaptionSegment>,
    pub(crate) transcript: Vec<TranscriptCue>,
    pub(crate) tracks_video: Vec<TrackMeta>,
    pub(crate) tracks_audio: Vec<TrackMeta>,
    pub(crate) project_items: Vec<ProjectItem>,
    pub(crate) seq: SequenceSettingsState,
}

/// Complete mutable studio state layered cleanly beside `DemoProjectState`.
pub(crate) struct StudioEditState {
    pub(crate) data: SnapshotPayload,
    pub(crate) history: HistoryStack,
    pub(crate) clipboard: Option<(u32, ClipProps)>,
    pub(crate) display_mode: DisplayMode,
    pub(crate) scope_mode: ScopeMode,
    pub(crate) scope_clamp: bool,
    pub(crate) scopes_cache: Option<(u64, ScopesSnapshot)>,
    pub(crate) linked_selection: bool,
    pub(crate) selection_follows_playhead: bool,
    pub(crate) show_through_edits: bool,
    pub(crate) ripple_markers: bool,
    pub(super) show_captions: bool,
    pub(crate) guides_locked: bool,
    pub(crate) dynamic_waveforms: bool,
    pub(crate) multicam_view: bool,
    pub(crate) proxies_enabled: bool,
    pub(crate) high_quality_playback: bool,
    pub(crate) language: &'static str,
    pub(crate) find_query: String,
    pub(crate) effects_search: String,
    pub(crate) marker_filter: String,
    pub(crate) media_browser_dir: String,
    pub(crate) export_preset_name: String,
    pub(crate) export_file_name: String,
    pub(crate) export_location: String,
    pub(crate) export_format: String,
    pub(crate) export_hw_encode: bool,
    pub(crate) export_gpu_composite: bool,
    pub(crate) export_audio: bool,
    pub(crate) export_queue: Vec<(String, String, String)>,
    pub(crate) recent_projects: Vec<String>,
    pub(crate) master_gain_db: f32,
    pub(crate) next_id: u32,
}

impl Default for StudioEditState {
    fn default() -> Self {
        let data = SnapshotPayload {
            selected_ids: Vec::new(),
            props: std::collections::BTreeMap::new(),
            markers: clip_ops::default_studio_markers(),
            layers: Vec::new(),
            selected_layer: None,
            captions: Vec::new(),
            transcript: graphics_captions::default_transcript(),
            tracks_video: bins_assets::default_video_tracks(),
            tracks_audio: bins_assets::default_audio_tracks(),
            project_items: bins_assets::default_project_items(),
            seq: SequenceSettingsState::default(),
        };
        let history = HistoryStack::new("Open Demo Project", data.clone());
        Self {
            data,
            history,
            clipboard: None,
            display_mode: DisplayMode::Composite,
            scope_mode: ScopeMode::RgbParade,
            scope_clamp: true,
            scopes_cache: None,
            linked_selection: true,
            selection_follows_playhead: false,
            show_through_edits: false,
            ripple_markers: true,
            show_captions: true,
            guides_locked: false,
            dynamic_waveforms: true,
            multicam_view: false,
            proxies_enabled: false,
            high_quality_playback: false,
            language: "English",
            find_query: String::new(),
            effects_search: String::new(),
            marker_filter: String::new(),
            media_browser_dir: ".".into(),
            export_preset_name: "Match Source – Adaptive High Bitrate".into(),
            export_file_name: "Main Edit".into(),
            export_location: "./exports".into(),
            export_format: "H.264".into(),
            export_hw_encode: true,
            export_gpu_composite: true,
            export_audio: true,
            export_queue: Vec::new(),
            recent_projects: vec!["Numera Wiz – Demo Project.nwproj".into()],
            master_gain_db: 0.0,
            next_id: 1000,
        }
    }
}

impl StudioEditState {
    pub(crate) fn alloc_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub(crate) fn record(&mut self, label: impl Into<String>) {
        self.history.push(label.into(), self.data.clone());
        self.scopes_cache = None;
    }

    pub(crate) fn undo(&mut self) -> Option<String> {
        let (lbl, snap) = self.history.undo()?;
        self.data = snap;
        self.scopes_cache = None;
        Some(lbl)
    }

    pub(crate) fn redo(&mut self) -> Option<String> {
        let (lbl, snap) = self.history.redo()?;
        self.data = snap;
        self.scopes_cache = None;
        Some(lbl)
    }

    pub(crate) fn jump_history(&mut self, index: usize) -> Option<String> {
        let (lbl, snap) = self.history.jump_to(index)?;
        self.data = snap;
        self.scopes_cache = None;
        Some(lbl)
    }

    pub(crate) fn primary_selected(&self) -> Option<u32> {
        self.data.selected_ids.first().copied()
    }

    pub(crate) fn props_of(&self, id: u32) -> ClipProps {
        self.data.props.get(&id).cloned().unwrap_or_default()
    }

    pub(crate) fn props_mut(&mut self, id: u32) -> &mut ClipProps {
        self.data.props.entry(id).or_default()
    }
}
