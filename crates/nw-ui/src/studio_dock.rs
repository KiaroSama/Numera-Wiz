//! Numera Wiz 4-quadrant docked NLE layout, 9 workspaces, independent splitters, and `Shift+1..9` focus keys.
//!
//! Uses crisp `2px` gutters, `0px` panel corners, `26px` tab strips with focus indicator,
//! and independently resizable row/column splitters.

use super::{
    WizApp,
    theme::{self, Tokens},
};
use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Key, Margin, RichText, Stroke, Vec2,
};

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

impl TopLeftTab {
    const ALL: [Self; 4] = [
        Self::Source,
        Self::EffectControls,
        Self::AudioClipMixer,
        Self::Metadata,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Source => "Source",
            Self::EffectControls => "Effect Controls",
            Self::AudioClipMixer => "Audio Clip Mixer",
            Self::Metadata => "Metadata",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum TopRightTab {
    #[default]
    Program,
    Scopes,
    Color,
    Reference,
}

impl TopRightTab {
    const ALL: [Self; 4] = [Self::Program, Self::Scopes, Self::Color, Self::Reference];

    fn title(self) -> &'static str {
        match self {
            Self::Program => "Program",
            Self::Scopes => "Video Scopes",
            Self::Color => "Color Grading",
            Self::Reference => "Reference",
        }
    }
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

impl BottomLeftTab {
    const ALL: [Self; 7] = [
        Self::Project,
        Self::MediaBrowser,
        Self::Effects,
        Self::Markers,
        Self::History,
        Self::Info,
        Self::MediaTools,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Project => "Project",
            Self::MediaBrowser => "Media Browser",
            Self::Effects => "Effects",
            Self::Markers => "Markers",
            Self::History => "History",
            Self::Info => "Info",
            Self::MediaTools => "Media Tools",
        }
    }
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

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Select => "Selection Tool (V)",
            Self::TrackSelect => "Track Select Forward (A)",
            Self::Ripple => "Ripple Edit (B)",
            Self::Roll => "Rolling Edit (N)",
            Self::RateStretch => "Rate Stretch (R)",
            Self::Razor => "Razor Tool (C)",
            Self::Slip => "Slip Tool (Y)",
            Self::Slide => "Slide Tool (U)",
            Self::Hand => "Hand Tool (H)",
            Self::Zoom => "Zoom Tool (Z)",
        }
    }
}

pub(super) struct StudioDockState {
    pub(super) workspace: WorkspacePreset,
    pub(super) focused: FocusZone,
    pub(super) top_left: TopLeftTab,
    pub(super) top_right: TopRightTab,
    pub(super) bottom_left: BottomLeftTab,
    pub(super) tool: TimelineTool,
    pub(super) timeline_zoom: f32,
    pub(super) snap_enabled: bool,
    pub(super) linked_av: bool,
    pub(super) safe_margins: bool,
    pub(super) playhead_frame: i64,
    pub(super) playing: bool,
    pub(super) top_ratio: f32,
    pub(super) top_col_ratio: f32,
    pub(super) bottom_col_ratio: f32,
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
            timeline_zoom: 1.0,
            snap_enabled: true,
            linked_av: true,
            safe_margins: false,
            playhead_frame: 0,
            playing: false,
            top_ratio: 0.56,
            top_col_ratio: 0.46,
            bottom_col_ratio: 0.34,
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

fn tab_strip<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    t: Tokens,
    tabs: &[T],
    selected: &mut T,
    focused: bool,
    title: impl Fn(T) -> &'static str,
) -> bool {
    let mut clicked_any = false;
    egui::Frame::NONE
        .fill(t.header_bg)
        .stroke(Stroke::new(1.0, t.border_subtle))
        .inner_margin(Margin::symmetric(4, 0))
        .show(ui, |ui| {
            ui.set_min_height(26.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(2.0, 0.0);
                for &tab in tabs {
                    let is_active = *selected == tab;
                    let label = title(tab);
                    let w = (label.chars().count() as f32 * 6.5 + 16.0).max(46.0);
                    let bg = if is_active {
                        t.panel_bg
                    } else {
                        Color32::TRANSPARENT
                    };
                    let text = RichText::new(label)
                        .font(FontId::new(
                            11.5,
                            if is_active {
                                FontFamily::Name("SemiBold".into())
                            } else {
                                FontFamily::Name("Medium".into())
                            },
                        ))
                        .color(if is_active { t.text } else { t.text_faint });
                    let btn = egui::Button::new(text)
                        .fill(bg)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::ZERO)
                        .selected(is_active);
                    let resp = ui
                        .add_sized(Vec2::new(w, 26.0), btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if is_active {
                        let line_color = if focused { t.accent } else { t.control_edge };
                        ui.painter().rect_filled(
                            egui::Rect::from_min_max(
                                egui::pos2(resp.rect.min.x, resp.rect.min.y),
                                egui::pos2(resp.rect.max.x, resp.rect.min.y + 2.0),
                            ),
                            CornerRadius::ZERO,
                            line_color,
                        );
                    }
                    if resp.clicked() {
                        *selected = tab;
                        clicked_any = true;
                        ui.ctx().request_repaint();
                    }
                }
            });
        });
    clicked_any
}

impl WizApp {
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

    pub(super) fn studio_editor_ui(&mut self, ui: &mut egui::Ui) {
        let t = self.current_tokens();
        let splitter = 6.0_f32;
        let rect = ui.available_rect_before_wrap();
        ui.painter().rect_filled(rect, CornerRadius::ZERO, t.app_bg);

        let total_w = (rect.width() - splitter).max(400.0);
        let total_h = (rect.height() - splitter).max(300.0);
        let top_h = (total_h * self.dock.top_ratio).clamp(150.0, (total_h - 150.0).max(150.0));
        let bot_h = (total_h - top_h).max(140.0);
        let top_left_w =
            (total_w * self.dock.top_col_ratio).clamp(220.0, (total_w - 220.0).max(220.0));
        let top_right_w = (total_w - top_left_w).max(220.0);
        let bot_left_w =
            (total_w * self.dock.bottom_col_ratio).clamp(220.0, (total_w - 260.0).max(220.0));
        let bot_right_w = (total_w - bot_left_w).max(260.0);

        let top_left_rect = egui::Rect::from_min_size(rect.min, Vec2::new(top_left_w, top_h));
        let top_right_rect = egui::Rect::from_min_size(
            egui::pos2(top_left_rect.max.x + splitter, rect.min.y),
            Vec2::new(top_right_w, top_h),
        );
        let bot_left_rect = egui::Rect::from_min_size(
            egui::pos2(rect.min.x, top_left_rect.max.y + splitter),
            Vec2::new(bot_left_w, bot_h),
        );
        let bot_right_rect = egui::Rect::from_min_size(
            egui::pos2(
                bot_left_rect.max.x + splitter,
                top_left_rect.max.y + splitter,
            ),
            Vec2::new(bot_right_w, bot_h),
        );

        // Independent draggable horizontal row splitter (top vs bottom)
        let h_split_rect = egui::Rect::from_min_size(
            egui::pos2(rect.min.x, top_left_rect.max.y),
            Vec2::new(rect.width(), splitter),
        );
        let h_resp = ui
            .interact(
                h_split_rect,
                egui::Id::unique("nw-split-row"),
                egui::Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::ResizeVertical);
        if h_resp.dragged() {
            self.dock.top_ratio =
                (self.dock.top_ratio + h_resp.drag_delta().y / total_h).clamp(0.18, 0.82);
            self.prefs.top_row_ratio = self.dock.top_ratio;
        }

        // Independent draggable vertical splitter for TOP row (Source vs Program)
        let vt_split_rect = egui::Rect::from_min_size(
            egui::pos2(top_left_rect.max.x, rect.min.y),
            Vec2::new(splitter, top_h),
        );
        let vt_resp = ui
            .interact(
                vt_split_rect,
                egui::Id::unique("nw-split-top-col"),
                egui::Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        if vt_resp.dragged() {
            self.dock.top_col_ratio =
                (self.dock.top_col_ratio + vt_resp.drag_delta().x / total_w).clamp(0.18, 0.82);
            self.prefs.top_col_ratio = self.dock.top_col_ratio;
        }

        // Independent draggable vertical splitter for BOTTOM row (Bins vs Timeline)
        let vb_split_rect = egui::Rect::from_min_size(
            egui::pos2(bot_left_rect.max.x, bot_left_rect.min.y),
            Vec2::new(splitter, bot_h),
        );
        let vb_resp = ui
            .interact(
                vb_split_rect,
                egui::Id::unique("nw-split-bot-col"),
                egui::Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        if vb_resp.dragged() {
            self.dock.bottom_col_ratio =
                (self.dock.bottom_col_ratio + vb_resp.drag_delta().x / total_w).clamp(0.18, 0.82);
            self.prefs.bottom_col_ratio = self.dock.bottom_col_ratio;
        }

        // Paint splitter tracks so grab zones are visually subtle and clear on hover
        for (sr, hovered) in [
            (h_split_rect, h_resp.hovered() || h_resp.dragged()),
            (vt_split_rect, vt_resp.hovered() || vt_resp.dragged()),
            (vb_split_rect, vb_resp.hovered() || vb_resp.dragged()),
        ] {
            ui.painter().rect_filled(
                sr,
                CornerRadius::ZERO,
                if hovered { t.accent } else { t.app_bg },
            );
        }

        let tl_focused = self.dock.focused == FocusZone::TopLeft;
        let tr_focused = self.dock.focused == FocusZone::TopRight;
        let bl_focused = self.dock.focused == FocusZone::BottomLeft;
        let tm_focused = self.dock.focused == FocusZone::Timeline;

        let mut tl_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("nw-quad-top-left")
                .max_rect(top_left_rect),
        );
        theme::dock_panel_frame(t, tl_focused).show(&mut tl_ui, |ui| {
            ui.set_min_size(top_left_rect.size());
            if tab_strip(
                ui,
                t,
                &TopLeftTab::ALL,
                &mut self.dock.top_left,
                tl_focused,
                TopLeftTab::title,
            ) {
                self.dock.focused = FocusZone::TopLeft;
            }
            self.render_top_left_panel(ui, t);
        });

        let mut tr_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("nw-quad-top-right")
                .max_rect(top_right_rect),
        );
        theme::dock_panel_frame(t, tr_focused).show(&mut tr_ui, |ui| {
            ui.set_min_size(top_right_rect.size());
            if tab_strip(
                ui,
                t,
                &TopRightTab::ALL,
                &mut self.dock.top_right,
                tr_focused,
                TopRightTab::title,
            ) {
                self.dock.focused = FocusZone::TopRight;
            }
            self.render_top_right_panel(ui, t);
        });

        let mut bl_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("nw-quad-bot-left")
                .max_rect(bot_left_rect),
        );
        theme::dock_panel_frame(t, bl_focused).show(&mut bl_ui, |ui| {
            ui.set_min_size(bot_left_rect.size());
            if tab_strip(
                ui,
                t,
                &BottomLeftTab::ALL,
                &mut self.dock.bottom_left,
                bl_focused,
                BottomLeftTab::title,
            ) {
                self.dock.focused = FocusZone::BottomLeft;
            }
            self.render_bottom_left_panel(ui, t);
        });

        let mut br_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("nw-quad-timeline")
                .max_rect(bot_right_rect),
        );
        theme::dock_panel_frame(t, tm_focused).show(&mut br_ui, |ui| {
            ui.set_min_size(bot_right_rect.size());
            self.render_timeline_zone(ui, t);
        });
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
