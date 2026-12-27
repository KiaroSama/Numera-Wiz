//! Numera Wiz 4-quadrant docked NLE layout, 9 workspaces, independent splitters, and `Shift+1..9` focus keys.
//!
//! Uses crisp `2px` gutters, `0px` panel corners, `26px` tab strips with focus indicator,
//! and independently resizable row/column splitters.

use eframe::egui::{self, Key};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum StudioMode {
    ImportTools,
    #[default]
    Edit,
    Export,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum WorkspacePreset {
    #[default]
    Editing,
    Assembly,
    Color,
    Effects,
    Audio,
    CaptionsAndGraphics,
    Learning,
    Review,
    AllPanels,
}

impl WorkspacePreset {
    pub(super) const ALL: [Self; 9] = [
        Self::Editing,
        Self::Assembly,
        Self::Color,
        Self::Effects,
        Self::Audio,
        Self::CaptionsAndGraphics,
        Self::Learning,
        Self::Review,
        Self::AllPanels,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Editing => "Editing",
            Self::Assembly => "Assembly",
            Self::Color => "Color",
            Self::Effects => "Effects",
            Self::Audio => "Audio",
            Self::CaptionsAndGraphics => "Captions and Graphics",
            Self::Learning => "Learning",
            Self::Review => "Review",
            Self::AllPanels => "All Panels",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum FocusZone {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    Timeline,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum TopLeftTab {
    #[default]
    Source,
    EffectControls,
    AudioClipMixer,
    Metadata,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum TopRightTab {
    #[default]
    Program,
    Scopes,
    Color,
    Reference,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum BottomLeftTab {
    #[default]
    Project,
    MediaBrowser,
    Effects,
    Markers,
    History,
    Info,
    MediaTools,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum TimelineTool {
    #[default]
    Select,
    TrackSelect,
    Ripple,
    Roll,
    RateStretch,
    Razor,
    Slip,
    Slide,
    Hand,
    Zoom,
}

#[cfg(test)]
impl TimelineTool {
    pub(super) const ALL: [Self; 10] = [
        Self::Select,
        Self::TrackSelect,
        Self::Ripple,
        Self::Roll,
        Self::RateStretch,
        Self::Razor,
        Self::Slip,
        Self::Slide,
        Self::Hand,
        Self::Zoom,
    ];
}

pub(super) struct StudioDockState {
    pub(super) workspace: WorkspacePreset,
    pub(super) focused: FocusZone,
    pub(super) top_left: TopLeftTab,
    pub(super) top_right: TopRightTab,
    pub(super) bottom_left: BottomLeftTab,
    pub(super) tool: TimelineTool,
    pub(super) active_tool: super::icons_tools::ToolId,
    pub(super) timeline_zoom: f32,
    pub(super) snap_enabled: bool,
    pub(super) linked_av: bool,
    pub(super) safe_margins: bool,
    pub(super) playhead_frame: i64,
    pub(super) playing: bool,
    pub(super) top_ratio: f32,
    pub(super) top_col_ratio: f32,
    pub(super) top_left_ratio: f32,
    pub(super) top_mid_ratio: f32,
    pub(super) bottom_col_ratio: f32,
    pub(super) meters_width: f32,
    pub(super) mark_in: Option<i64>,
    pub(super) mark_out: Option<i64>,
    pub(super) markers: Vec<(i64, String)>,
    pub(super) a1_muted: bool,
    pub(super) a1_solo: bool,
}

impl Default for StudioDockState {
    fn default() -> Self {
        Self {
            workspace: WorkspacePreset::Editing,
            focused: FocusZone::Timeline,
            top_left: TopLeftTab::Source,
            top_right: TopRightTab::Program,
            bottom_left: BottomLeftTab::Project,
            tool: TimelineTool::Select,
            active_tool: super::icons_tools::ToolId::Selection,
            timeline_zoom: 1.0,
            snap_enabled: true,
            linked_av: true,
            safe_margins: false,
            playhead_frame: super::demo_project::DEMO_INITIAL_PLAYHEAD_FRAME,
            playing: false,
            top_ratio: 0.54,
            top_col_ratio: 0.46,
            top_left_ratio: 0.355,
            top_mid_ratio: 0.365,
            bottom_col_ratio: 0.285,
            meters_width: 62.0,
            mark_in: None,
            mark_out: None,
            markers: Vec::new(),
            a1_muted: false,
            a1_solo: false,
        }
    }
}

impl StudioDockState {
    pub(super) fn apply_preset(&mut self, preset: WorkspacePreset) {
        self.workspace = preset;
        match preset {
            WorkspacePreset::Editing => {
                self.top_left = TopLeftTab::Source;
                self.top_right = TopRightTab::Program;
                self.bottom_left = BottomLeftTab::Project;
                self.top_ratio = 0.56;
                self.top_col_ratio = 0.48;
                self.bottom_col_ratio = 0.34;
                self.focused = FocusZone::Timeline;
            }
            WorkspacePreset::Assembly => {
                self.top_left = TopLeftTab::Source;
                self.top_right = TopRightTab::Program;
                self.bottom_left = BottomLeftTab::MediaBrowser;
                self.top_ratio = 0.48;
                self.top_col_ratio = 0.54;
                self.bottom_col_ratio = 0.38;
                self.focused = FocusZone::BottomLeft;
            }
            WorkspacePreset::Color => {
                self.top_left = TopLeftTab::EffectControls;
                self.top_right = TopRightTab::Scopes;
                self.bottom_left = BottomLeftTab::Info;
                self.top_ratio = 0.62;
                self.top_col_ratio = 0.40;
                self.bottom_col_ratio = 0.32;
                self.focused = FocusZone::TopRight;
            }
            WorkspacePreset::Effects => {
                self.top_left = TopLeftTab::EffectControls;
                self.top_right = TopRightTab::Program;
                self.bottom_left = BottomLeftTab::Effects;
                self.top_ratio = 0.56;
                self.top_col_ratio = 0.42;
                self.bottom_col_ratio = 0.36;
                self.focused = FocusZone::BottomLeft;
            }
            WorkspacePreset::Audio => {
                self.top_left = TopLeftTab::AudioClipMixer;
                self.top_right = TopRightTab::Program;
                self.bottom_left = BottomLeftTab::MediaTools;
                self.top_ratio = 0.54;
                self.top_col_ratio = 0.50;
                self.bottom_col_ratio = 0.35;
                self.focused = FocusZone::TopLeft;
            }
            WorkspacePreset::CaptionsAndGraphics => {
                self.top_left = TopLeftTab::Metadata;
                self.top_right = TopRightTab::Program;
                self.bottom_left = BottomLeftTab::MediaTools;
                self.top_ratio = 0.58;
                self.top_col_ratio = 0.38;
                self.bottom_col_ratio = 0.34;
                self.focused = FocusZone::TopRight;
            }
            WorkspacePreset::Learning => {
                self.top_left = TopLeftTab::Source;
                self.top_right = TopRightTab::Program;
                self.bottom_left = BottomLeftTab::Info;
                self.top_ratio = 0.52;
                self.top_col_ratio = 0.46;
                self.bottom_col_ratio = 0.34;
                self.focused = FocusZone::TopLeft;
            }
            WorkspacePreset::Review => {
                self.top_left = TopLeftTab::Metadata;
                self.top_right = TopRightTab::Reference;
                self.bottom_left = BottomLeftTab::Markers;
                self.top_ratio = 0.60;
                self.top_col_ratio = 0.42;
                self.bottom_col_ratio = 0.34;
                self.focused = FocusZone::BottomLeft;
            }
            WorkspacePreset::AllPanels => {
                self.top_left = TopLeftTab::EffectControls;
                self.top_right = TopRightTab::Color;
                self.bottom_left = BottomLeftTab::Effects;
                self.top_ratio = 0.54;
                self.top_col_ratio = 0.46;
                self.bottom_col_ratio = 0.36;
                self.focused = FocusZone::Timeline;
            }
        }
    }

    pub(super) fn focus_top_left(&mut self, tab: TopLeftTab) {
        self.top_left = tab;
        self.focused = FocusZone::TopLeft;
    }

    pub(super) fn focus_top_right(&mut self, tab: TopRightTab) {
        self.top_right = tab;
        self.focused = FocusZone::TopRight;
    }

    pub(super) fn focus_bottom_left(&mut self, tab: BottomLeftTab) {
        self.bottom_left = tab;
        self.focused = FocusZone::BottomLeft;
    }

    pub(super) fn focus_label(self_focus: FocusZone) -> &'static str {
        match self_focus {
            FocusZone::TopLeft => "Monitor / Controls",
            FocusZone::TopRight => "Program / Scopes",
            FocusZone::BottomLeft => "Project / Bins",
            FocusZone::Timeline => "Timeline",
        }
    }
}

impl super::WizApp {
    pub(super) fn handle_studio_panel_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.text_edit_focused() || self.palette.open {
            return;
        }
        let shift_num = ctx.input_mut(|i| {
            let keys = [
                (Key::Num1, 1),
                (Key::Num2, 2),
                (Key::Num3, 3),
                (Key::Num4, 4),
                (Key::Num5, 5),
                (Key::Num6, 6),
                (Key::Num7, 7),
                (Key::Num8, 8),
                (Key::Num9, 9),
            ];
            for (k, n) in keys {
                if i.consume_key(egui::Modifiers::SHIFT, k) {
                    return Some(n);
                }
            }
            None
        });
        if let Some(n) = shift_num {
            self.open_edit_mode(ctx);
            match n {
                1 => self.dock.focus_bottom_left(BottomLeftTab::Project),
                2 => self.dock.focus_top_left(TopLeftTab::Source),
                3 => self.dock.focused = FocusZone::Timeline,
                4 => self.dock.focus_top_right(TopRightTab::Program),
                5 => self.dock.focus_top_left(TopLeftTab::EffectControls),
                6 => self.apply_workspace(WorkspacePreset::Audio, ctx),
                7 => self.dock.focus_bottom_left(BottomLeftTab::Effects),
                8 => self.dock.focus_bottom_left(BottomLeftTab::MediaBrowser),
                9 => self.dock.focus_top_left(TopLeftTab::AudioClipMixer),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_nine_studio_workspaces_switch_cleanly() {
        let mut dock = StudioDockState::default();
        assert_eq!(WorkspacePreset::ALL.len(), 9);
        for ws in WorkspacePreset::ALL {
            dock.apply_preset(ws);
            assert_eq!(dock.workspace, ws);
        }
        dock.apply_preset(WorkspacePreset::Color);
        assert_eq!(dock.top_right, TopRightTab::Scopes);
        dock.apply_preset(WorkspacePreset::Effects);
        assert_eq!(dock.bottom_left, BottomLeftTab::Effects);
    }
}
