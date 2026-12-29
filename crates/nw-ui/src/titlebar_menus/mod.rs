//! Complete 9-menu + nested submenu hierarchy inside the unified custom title bar.
//! Matches every audited menu item, submenu, shortcut, toggle checkmark, and enabled state.

mod clip_seq;
mod dispatch;
mod file_edit;
mod markers_gfx;
mod view_win_help;

use super::{
    WizApp,
    studio_dock::WorkspacePreset,
    studio_engine::{DisplayMode, GeneratedItemKind, GraphicsKind, LabelColor, TimeInterpolation},
    studio_shell::MediaToolTab,
    theme::Tokens,
};
use eframe::egui::{self, Color32, Stroke};
use nw_domain::preferences::StudioPalette;
use std::cell::Cell;

#[derive(Clone, Copy)]
pub(super) enum MenuAct {
    // File
    NewProject,
    OpenDemoProject,
    NewSequence,
    NewGenerated(GeneratedItemKind),
    TriggerImport,
    ImportFromMediaBrowser,
    MaterializeDemo,
    Save,
    Revert,
    LinkMedia,
    MakeOffline,
    ProjectSettings(u8),
    ProjectManager,
    OpenExport,
    ToggleQuickExport,
    ExportFrame,
    ExportMarkersCsv,
    ExportCaptionsSrt,
    RequestClose,
    // Edit
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    PasteAttributes,
    RemoveAttributes,
    ClearClip,
    RippleDelete,
    SelectAll,
    DeselectAll,
    Find,
    DuplicateClip,
    SetLabel(LabelColor),
    OpenPalette,
    OpenCommands,
    OpenShortcuts,
    OpenPrefs,
    SetLanguage(&'static str),
    GpuProbe,
    // Clip
    SpeedDuration,
    AudioGain,
    AudioChannels,
    ToggleClipEnabled,
    ToggleClipLinked,
    ToggleClipGrouped,
    TimeInterp(TimeInterpolation),
    ApplyDefaultTransition,
    InsertClip,
    OverwriteClip,
    // Sequence
    SequenceSettings,
    AddEdit,
    AddEditAllTracks,
    Lift,
    Extract,
    CloseGap,
    ToggleSnap,
    ToggleLinkedSel,
    ToggleSelFollows,
    ToggleThroughEdits,
    AddTracks,
    DeleteTracks,
    AddCaptionAtPlayhead,
    CaptionsFromTranscript,
    ToggleCaptions,
    // Markers
    MarkIn,
    MarkOut,
    MarkClip,
    GoToIn,
    GoToOut,
    ClearIn,
    ClearOut,
    ClearInOut,
    AddMarker,
    AddChapterMarker,
    NextMarker,
    PrevMarker,
    ClearMarkers,
    ToggleRippleMarkers,
    // Graphics
    NewLayer(GraphicsKind),
    AlignLayer(u8),
    ArrangeLayer(u8),
    ResetGraphics,
    // View
    ToggleProxies,
    ZoomIn,
    ZoomOut,
    ZoomToSeq,
    ToggleHighQuality,
    SetDisplayMode(DisplayMode),
    ToggleRulers,
    ToggleGuides,
    ToggleLockGuides,
    ToggleSnapGuides,
    AddHorizontalGuide,
    AddVerticalGuide,
    ClearGuides,
    ToggleDynamicWaveforms,
    ToggleMulticam,
    ToggleTheme,
    Palette(StudioPalette),
    // Window
    Workspace(WorkspacePreset),
    FocusPanel(&'static str),
    OpenImport(MediaToolTab),
    OpenEdit,
    OpenEffects,
    OpenEvents,
    // Help
    OpenDonate,
    OpenRepo,
    OpenIssues,
    SystemReport,
    OpenAbout,
    TogglePlay,
    OpenHome,
}

impl WizApp {
    pub(super) fn inline_menus(
        &mut self,
        ui: &mut egui::Ui,
        t: Tokens,
        switch_ok: bool,
        _idle: bool,
        _project_open: bool,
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
        let has_sel = self.studio.primary_selected().is_some();
        let has_clip = self.studio.clipboard.is_some();
        let can_undo = self.studio.history.can_undo();
        let can_redo = self.studio.history.can_redo();
        let has_layer = self.studio.data.selected_layer.is_some();
        let has_caps = !self.studio.data.captions.is_empty();

        let mut help_max_x = 0.0_f32;
        egui::MenuBar::new().ui(ui, |ui| {
            file_edit::render_file_menu(
                ui,
                t,
                mark_open,
                switch_ok,
                intake_ok,
                has_sel,
                has_caps,
                self.project_dirty,
                &mut act,
            );
            file_edit::render_edit_menu(
                ui,
                t,
                mark_open,
                switch_ok,
                has_sel,
                has_clip,
                can_undo,
                can_redo,
                self.studio.language,
                &mut act,
            );
            clip_seq::render_clip_menu(ui, t, mark_open, has_sel, &mut act);
            clip_seq::render_sequence_menu(
                ui,
                t,
                mark_open,
                has_sel,
                self.dock.snap_enabled,
                self.studio.linked_selection,
                self.studio.selection_follows_playhead,
                self.studio.show_through_edits,
                self.studio.show_captions,
                &mut act,
            );
            markers_gfx::render_markers_menu(
                ui,
                t,
                mark_open,
                !self.studio.data.markers.is_empty(),
                self.studio.ripple_markers,
                &mut act,
            );
            markers_gfx::render_graphics_menu(ui, t, mark_open, has_layer, switch_ok, &mut act);
            view_win_help::render_view_menu(
                ui,
                t,
                mark_open,
                self.studio.proxies_enabled,
                self.studio.high_quality_playback,
                self.studio.display_mode,
                self.prefs.show_rulers,
                self.demo.safe_margins,
                self.studio.guides_locked,
                self.prefs.snap_to_guides,
                self.studio.dynamic_waveforms,
                self.studio.multicam_view,
                &mut act,
            );
            view_win_help::render_window_menu(
                ui,
                t,
                mark_open,
                switch_ok,
                self.dock.workspace,
                &mut act,
            );
            help_max_x = view_win_help::render_help_menu(ui, t, mark_open, &mut act);
        });

        // V13-BACKLOG-002: dismiss open modals whenever any top menu dropdown opens.
        if opened_any.get() && !ctx.memory(|m| m.everything_is_visible()) {
            self.close_transient_overlays();
        }
        if let Some(chosen) = act {
            self.close_transient_overlays();
            self.dispatch_menu_action(chosen, &ctx);
        }
        help_max_x
    }
}
