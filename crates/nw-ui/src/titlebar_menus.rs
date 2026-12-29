//! Inline `File`..`Help` menu bar inside the unified custom title bar (`V13-BACKLOG-002` fixed:
//! opening ANY of the 9 top menus immediately dismisses transient modals/overlays).

use super::{
    Action, WizApp, donate_dialog::REPO_URL, menu_bar::menu_item, studio_dock::WorkspacePreset,
    studio_shell::MediaToolTab, theme::Tokens, titlebar::inline_menu_button,
};
use eframe::egui::{self, Color32, Stroke};
use nw_domain::{gpu_accel::STATUS_COMMAND, preferences::StudioPalette};
use serde_json::json;
use std::cell::Cell;

#[derive(Clone, Copy)]
enum MenuAct {
    OpenPrefs,
    OpenDonate,
    OpenAbout,
    OpenPalette,
    OpenCommands,
    OpenEffects,
    OpenImport(MediaToolTab),
    OpenEdit,
    OpenExport,
    OpenMediaTools,
    OpenShortcuts,
    TogglePlay,
    SplitPlayhead,
    AddMarker,
    ToggleGuides,
    AddHorizontalGuide,
    AddVerticalGuide,
    ClearGuides,
    ToggleRulers,
    ToggleSnap,
    GpuProbe,
    Workspace(WorkspacePreset),
    ToggleTheme,
    Palette(StudioPalette),
    OpenRepo,
    RequestClose,
    TriggerImport,
    ToggleQuickExport,
    ToggleDirty,
    NewProject,
    MaterializeDemo,
    FocusHistory,
    FocusScopes,
    FocusColor,
    OpenEvents,
}

impl WizApp {
    pub(super) fn inline_menus(
        &mut self,
        ui: &mut egui::Ui,
        t: Tokens,
        switch_ok: bool,
        idle: bool,
        project_open: bool,
        intake_ok: bool,
    ) -> f32 {
        let s = ui.style_mut();
        s.spacing.button_padding = egui::vec2(8.0, 4.0);
        s.spacing.item_spacing = egui::vec2(4.0, 2.0);
        s.visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        s.visuals.widgets.inactive.bg_stroke = Stroke::NONE;
        s.visuals.widgets.hovered.weak_bg_fill = t.row_selected;
        s.visuals.widgets.hovered.bg_stroke = Stroke::NONE;
        s.visuals.widgets.open.weak_bg_fill = t.accent_soft;
        s.visuals.widgets.open.bg_stroke = Stroke::NONE;

        let mut act: Option<MenuAct> = None;
        let opened_any = Cell::new(false);
        let mark_open = || opened_any.set(true);
        let ctx = ui.ctx().clone();

        let mut help_max_x = 0.0_f32;
        egui::MenuBar::new().ui(ui, |ui| {
            inline_menu_button(ui, t, "File", mark_open, |ui| {
                if menu_item(ui, switch_ok, "New Project…", "Ctrl+Alt+N") {
                    act = Some(MenuAct::NewProject);
                }
                if menu_item(ui, intake_ok, "Import Media…", "Ctrl+I") {
                    act = Some(MenuAct::TriggerImport);
                }
                if menu_item(ui, true, "Save Demo Media Files (.mp4)…", "") {
                    act = Some(MenuAct::MaterializeDemo);
                }
                if menu_item(ui, true, "Quick Export…", "Ctrl+Alt+M") {
                    act = Some(MenuAct::ToggleQuickExport);
                }
                if menu_item(ui, switch_ok, "Export Studio…", "Ctrl+M") {
                    act = Some(MenuAct::OpenExport);
                }
                ui.separator();
                if menu_item(ui, true, "Mark Unsaved (Test Exit Prompt)", "") {
                    act = Some(MenuAct::ToggleDirty);
                }
                if menu_item(ui, true, "Exit", "Alt+F4") {
                    act = Some(MenuAct::RequestClose);
                }
            });
            inline_menu_button(ui, t, "Edit", mark_open, |ui| {
                let can_undo = project_open && idle;
                if menu_item(ui, can_undo, "Undo", "Ctrl+Z") {
                    act = Some(MenuAct::FocusHistory);
                }
                if menu_item(ui, can_undo, "Redo", "Ctrl+Shift+Z") {
                    act = Some(MenuAct::FocusHistory);
                }
                ui.separator();
                if menu_item(ui, true, "Command Palette…", "Ctrl+K") {
                    act = Some(MenuAct::OpenPalette);
                }
                if menu_item(
                    ui,
                    switch_ok,
                    &format!(
                        "Command Explorer ({})…",
                        nw_domain::commands::active_registry().len()
                    ),
                    "",
                ) {
                    act = Some(MenuAct::OpenCommands);
                }
                ui.separator();
                if menu_item(ui, true, "Keyboard Shortcuts…", "Ctrl+Alt+K") {
                    act = Some(MenuAct::OpenShortcuts);
                }
                if menu_item(ui, true, "Preferences…", "Ctrl+,") {
                    act = Some(MenuAct::OpenPrefs);
                }
                if menu_item(ui, switch_ok, "GPU & Engine Status…", "") {
                    act = Some(MenuAct::GpuProbe);
                }
            });
            inline_menu_button(ui, t, "Clip", mark_open, |ui| {
                if menu_item(ui, true, "Split at Playhead", "C") {
                    act = Some(MenuAct::SplitPlayhead);
                }
                if menu_item(ui, switch_ok, "Packet Cut…", "") {
                    act = Some(MenuAct::OpenImport(MediaToolTab::CutAndJoin));
                }
                if menu_item(ui, switch_ok, "Retime / Speed…", "") {
                    act = Some(MenuAct::OpenImport(MediaToolTab::VideoAndEncode));
                }
            });
            inline_menu_button(ui, t, "Sequence", mark_open, |ui| {
                if menu_item(ui, true, "Play / Pause", "Space") {
                    act = Some(MenuAct::TogglePlay);
                }
                if menu_item(ui, true, "Razor Cut at Playhead", "C") {
                    act = Some(MenuAct::SplitPlayhead);
                }
                if menu_item(ui, switch_ok, "Join / Append Clips…", "") {
                    act = Some(MenuAct::OpenImport(MediaToolTab::CutAndJoin));
                }
            });
            inline_menu_button(ui, t, "Markers", mark_open, |ui| {
                if menu_item(ui, true, "Add Marker", "M") {
                    act = Some(MenuAct::AddMarker);
                }
                if menu_item(ui, switch_ok, "Chapters & Cues…", "") {
                    act = Some(MenuAct::OpenImport(MediaToolTab::StreamCleanup));
                }
            });
            inline_menu_button(ui, t, "Graphics", mark_open, |ui| {
                if menu_item(ui, switch_ok, "Burn Subtitles / Captions…", "") {
                    act = Some(MenuAct::OpenImport(MediaToolTab::SubtitlesAndCovers));
                }
                if menu_item(ui, switch_ok, "Effects Catalog (481)…", "") {
                    act = Some(MenuAct::OpenEffects);
                }
            });
            inline_menu_button(ui, t, "View", mark_open, |ui| {
                if menu_item(ui, true, "Show Rulers", "") {
                    act = Some(MenuAct::ToggleRulers);
                }
                if menu_item(ui, true, "Snap to Guides", "") {
                    act = Some(MenuAct::ToggleSnap);
                }
                if menu_item(ui, true, "Toggle Safe Margins", "") {
                    act = Some(MenuAct::ToggleGuides);
                }
                if menu_item(ui, true, "Add Horizontal Guide", "") {
                    act = Some(MenuAct::AddHorizontalGuide);
                }
                if menu_item(ui, true, "Add Vertical Guide", "") {
                    act = Some(MenuAct::AddVerticalGuide);
                }
                if menu_item(ui, true, "Clear Guides", "") {
                    act = Some(MenuAct::ClearGuides);
                }
                ui.separator();
                if menu_item(ui, true, "Switch Dark / Light Theme", "") {
                    act = Some(MenuAct::ToggleTheme);
                }
                for p in [
                    StudioPalette::Graphite,
                    StudioPalette::Obsidian,
                    StudioPalette::Daylight,
                ] {
                    if menu_item(ui, true, &format!("Palette: {}", p.label()), "") {
                        act = Some(MenuAct::Palette(p));
                    }
                }
            });
            inline_menu_button(ui, t, "Window", mark_open, |ui| {
                for preset in WorkspacePreset::ALL {
                    if menu_item(ui, switch_ok, &format!("Workspace: {}", preset.label()), "") {
                        act = Some(MenuAct::Workspace(preset));
                    }
                }
                ui.separator();
                if menu_item(ui, switch_ok, "Media Tools (FFmWiz & MuxCls)", "") {
                    act = Some(MenuAct::OpenMediaTools);
                }
                if menu_item(ui, switch_ok, "Video Scopes", "") {
                    act = Some(MenuAct::FocusScopes);
                }
                if menu_item(ui, switch_ok, "Color Grading", "") {
                    act = Some(MenuAct::FocusColor);
                }
                if menu_item(ui, switch_ok, "Editor Workspace", "") {
                    act = Some(MenuAct::OpenEdit);
                }
                if menu_item(ui, true, "Events Log", "") {
                    act = Some(MenuAct::OpenEvents);
                }
            });
            let help_resp = inline_menu_button(ui, t, "Help", mark_open, |ui| {
                if menu_item(ui, true, "Donate / Support Numera Wiz…", "") {
                    act = Some(MenuAct::OpenDonate);
                }
                if menu_item(ui, true, "Open GitHub Repository", "") {
                    act = Some(MenuAct::OpenRepo);
                }
                ui.separator();
                if menu_item(ui, true, "About Numera Wiz…", "") {
                    act = Some(MenuAct::OpenAbout);
                }
            });
            help_max_x = help_resp.rect.max.x;
        });

        // V13-BACKLOG-002: dismiss open modals whenever any top menu dropdown opens.
        // Skip during egui's `everything_is_visible` test passes where closed menus execute.
        if opened_any.get() && !ctx.memory(|m| m.everything_is_visible()) {
            self.close_transient_overlays();
        }
        let Some(chosen) = act else {
            return help_max_x;
        };
        self.close_transient_overlays();
        match chosen {
            MenuAct::OpenPrefs => self.prefs_open = true,
            MenuAct::OpenDonate => self.donate_open = true,
            MenuAct::OpenAbout => self.about_open = true,
            MenuAct::OpenPalette => self.palette.open_palette(),
            MenuAct::OpenCommands => self.open_commands(&ctx),
            MenuAct::OpenEffects => {
                self.command_workspace.open = false;
                self.projects.active = false;
                self.effects_ui.open = true;
            }
            MenuAct::OpenImport(tab) => self.open_import_tab(tab),
            MenuAct::OpenEdit => self.open_edit_mode(&ctx),
            MenuAct::OpenExport => self.open_export_mode(),
            MenuAct::OpenMediaTools => self.open_import_tab(MediaToolTab::QuickTools),
            MenuAct::OpenShortcuts => {
                self.open_edit_mode(&ctx);
                self.projects.open_shortcuts_window();
            }
            MenuAct::TogglePlay => {
                self.dock.playing = !self.dock.playing;
                self.status = if self.dock.playing {
                    "Playing Main Edit sequence.".into()
                } else {
                    "Playback paused.".into()
                };
            }
            MenuAct::SplitPlayhead => {
                if self.demo.split_at_playhead(self.dock.playhead_frame) {
                    self.project_dirty = true;
                    self.status = "Split clip at playhead.".into();
                } else {
                    self.status = "Move playhead inside a V1 clip to split.".into();
                }
            }
            MenuAct::AddMarker => {
                self.dock.markers.push((
                    self.dock.playhead_frame,
                    format!("Marker {}", self.dock.markers.len() + 1),
                ));
                self.project_dirty = true;
                self.status = "Added sequence marker at playhead.".into();
            }
            MenuAct::ToggleGuides => self.demo.safe_margins = !self.demo.safe_margins,
            MenuAct::AddHorizontalGuide => {
                self.guides.add_horizontal_center();
                self.status = "Added horizontal monitor guide.".into();
            }
            MenuAct::AddVerticalGuide => {
                self.guides.add_vertical_center();
                self.status = "Added vertical monitor guide.".into();
            }
            MenuAct::ClearGuides => {
                self.guides.clear();
                self.status = "Cleared monitor guides.".into();
            }
            MenuAct::ToggleRulers => {
                self.prefs.show_rulers = !self.prefs.show_rulers;
                self.apply_preferences(&ctx);
            }
            MenuAct::ToggleSnap => {
                self.prefs.snap_to_guides = !self.prefs.snap_to_guides;
                self.apply_preferences(&ctx);
            }
            MenuAct::GpuProbe => {
                self.open_import_tab(MediaToolTab::System);
                self.query(
                    STATUS_COMMAND,
                    json!({"probe": true}),
                    Action::GpuStatus,
                    &ctx,
                );
            }
            MenuAct::Workspace(preset) => {
                self.dock.apply_preset(preset);
                self.open_edit_mode(&ctx);
            }
            MenuAct::ToggleTheme => self.toggle_theme(&ctx),
            MenuAct::Palette(p) => {
                self.prefs.palette = p;
                self.apply_preferences(&ctx);
            }
            MenuAct::OpenRepo => ctx.open_url(egui::OpenUrl::new_tab(REPO_URL)),
            MenuAct::RequestClose => self.request_exit(&ctx),
            MenuAct::TriggerImport => {
                self.open_import_tab(MediaToolTab::StreamCleanup);
                self.status = "Drop media files or use Open / Register Media.".into();
            }
            MenuAct::ToggleQuickExport => self.quick_export.open = true,
            MenuAct::ToggleDirty => {
                self.project_dirty = !self.project_dirty;
                self.status = format!("Unsaved state: {}", self.project_dirty);
            }
            MenuAct::NewProject => {
                self.demo = super::demo_project::DemoProjectState::default();
                self.dock.playhead_frame = super::demo_project::DEMO_INITIAL_PLAYHEAD_FRAME;
                self.open_edit_mode(&ctx);
            }
            MenuAct::MaterializeDemo => {
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let dir = super::demo_materialize::default_demo_dir(
                        (!self.prefs.cache_dir.trim().is_empty())
                            .then_some(self.prefs.cache_dir.as_str()),
                    );
                    let ff = (!self.prefs.ffmpeg_path.trim().is_empty())
                        .then(|| self.prefs.ffmpeg_path.clone());
                    self.status = super::demo_materialize::spawn_materialize_all(dir, ff);
                }
                #[cfg(target_arch = "wasm32")]
                {
                    self.status = "Demo video export runs on desktop builds with FFmpeg.".into();
                }
            }
            MenuAct::FocusHistory => {
                self.open_edit_mode(&ctx);
                self.dock
                    .focus_bottom_left(super::studio_dock::BottomLeftTab::History);
            }
            MenuAct::FocusScopes => {
                self.open_edit_mode(&ctx);
                self.dock
                    .focus_top_right(super::studio_dock::TopRightTab::Scopes);
            }
            MenuAct::FocusColor => {
                self.open_edit_mode(&ctx);
                self.dock
                    .focus_top_right(super::studio_dock::TopRightTab::Color);
            }
            MenuAct::OpenEvents => self.event_window.open = true,
        }
        help_max_x
    }
}
