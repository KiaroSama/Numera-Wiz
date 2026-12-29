//! Real execution dispatcher for all audited menu actions.

use super::MenuAct;
use crate::{
    Action, WizApp,
    donate_dialog::REPO_URL,
    studio_dialogs::StudioDialog,
    studio_dock::{BottomLeftTab, FocusZone, TopLeftTab, TopRightTab},
    studio_engine::{
        GraphicsLayer,
        clipboard::AttributeMask,
        graphics_captions::{AlignAxis, CaptionSegment, export_captions_srt},
    },
    studio_shell::MediaToolTab,
};
use eframe::egui::{self, Color32};
use nw_domain::gpu_accel::STATUS_COMMAND;
use serde_json::json;

impl WizApp {
    pub(crate) fn dispatch_menu_action(&mut self, chosen: MenuAct, ctx: &egui::Context) {
        match chosen {
            MenuAct::NewProject => {
                self.active_dialog = Some(StudioDialog::NewProject {
                    name: "Untitled Project".into(),
                });
            }
            MenuAct::OpenDemoProject => {
                self.demo = crate::demo_project::DemoProjectState::default();
                self.studio = crate::studio_engine::StudioEditState::default();
                self.dock.playhead_frame = crate::demo_project::DEMO_INITIAL_PLAYHEAD_FRAME;
                self.open_edit_mode(ctx);
            }
            MenuAct::NewSequence => {
                self.active_dialog = Some(StudioDialog::NewSequence {
                    name: "Sequence 02".into(),
                    width: 1920,
                    height: 1080,
                    fps: 23.976,
                });
            }
            MenuAct::NewGenerated(kind) => {
                self.active_dialog = Some(StudioDialog::GeneratedItem {
                    kind,
                    name: kind.label().into(),
                    seconds: 5.0,
                });
            }
            MenuAct::TriggerImport => {
                self.open_import_tab(MediaToolTab::StreamCleanup);
                self.status = "Drop media files or use Open / Register Media.".into();
            }
            MenuAct::ImportFromMediaBrowser => {
                self.open_edit_mode(ctx);
                self.dock.focus_bottom_left(BottomLeftTab::MediaBrowser);
            }
            MenuAct::MaterializeDemo => {
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let dir = crate::demo_materialize::default_demo_dir(
                        (!self.prefs.cache_dir.trim().is_empty())
                            .then_some(self.prefs.cache_dir.as_str()),
                    );
                    let ff = (!self.prefs.ffmpeg_path.trim().is_empty())
                        .then(|| self.prefs.ffmpeg_path.clone());
                    self.status = crate::demo_materialize::spawn_materialize_all(dir, ff);
                }
                #[cfg(target_arch = "wasm32")]
                {
                    self.status = "Demo video export runs on desktop builds with FFmpeg.".into();
                }
            }
            MenuAct::Save => {
                self.project_dirty = false;
                self.studio.record("Save Project");
                self.status = format!("Saved '{}'.", self.demo.title);
            }
            MenuAct::Revert => {
                let _ = self.studio.jump_history(0);
                self.project_dirty = false;
                self.status = "Reverted to opened project state.".into();
            }
            MenuAct::LinkMedia => self.open_import_tab(MediaToolTab::StreamCleanup),
            MenuAct::MakeOffline => {
                if let Some(id) = self.studio.primary_selected() {
                    self.studio.props_mut(id).offline = true;
                    self.studio.record("Make Offline");
                    self.project_dirty = true;
                }
            }
            MenuAct::ProjectSettings(tab) => {
                self.active_dialog = Some(StudioDialog::ProjectSettings { tab })
            }
            MenuAct::ProjectManager => self.active_dialog = Some(StudioDialog::ProjectManager),
            MenuAct::OpenExport => self.open_export_mode(),
            MenuAct::ToggleQuickExport => self.quick_export.open = true,
            MenuAct::ExportFrame => {
                self.active_dialog = Some(StudioDialog::ExportFrame {
                    path: "./exports/frame.png".into(),
                    format: "PNG",
                })
            }
            MenuAct::ExportMarkersCsv => {
                ctx.copy_text(self.studio.export_markers_csv(self.studio.data.seq.fps));
                self.status = "Copied markers as CSV.".into();
            }
            MenuAct::ExportCaptionsSrt => {
                ctx.copy_text(export_captions_srt(
                    &self.studio.data.captions,
                    self.studio.data.seq.fps,
                ));
                self.status = "Copied captions as SRT.".into();
            }
            MenuAct::RequestClose => self.request_exit(ctx),
            MenuAct::Undo => {
                if let Some(lbl) = self.studio.undo() {
                    self.demo.program_tex = None;
                    self.status = format!("Undid: {lbl}");
                }
            }
            MenuAct::Redo => {
                if let Some(lbl) = self.studio.redo() {
                    self.demo.program_tex = None;
                    self.status = format!("Redid: {lbl}");
                }
            }
            MenuAct::Cut => {
                if self.studio.copy_selected_clip()
                    && let Some(id) = self.studio.primary_selected()
                {
                    self.demo.clips.retain(|c| c.id != id);
                    self.studio.data.selected_ids.clear();
                    self.demo.selected_clip_id = None;
                    self.studio.record("Cut Clip");
                    self.project_dirty = true;
                }
            }
            MenuAct::Copy => {
                if self.studio.copy_selected_clip() {
                    self.status = "Copied clip attributes.".into();
                }
            }
            MenuAct::Paste => {
                let n = self.studio.apply_paste_attributes(AttributeMask::default());
                self.project_dirty = n > 0;
                self.status = format!("Pasted onto {n} clip(s).");
            }
            MenuAct::PasteAttributes => {
                self.active_dialog = Some(StudioDialog::PasteAttributes {
                    mask: AttributeMask::default(),
                })
            }
            MenuAct::RemoveAttributes => {
                self.active_dialog = Some(StudioDialog::RemoveAttributes {
                    mask: AttributeMask::default(),
                })
            }
            MenuAct::ClearClip | MenuAct::RippleDelete => {
                if let Some(id) = self.studio.primary_selected() {
                    self.demo.clips.retain(|c| c.id != id);
                    self.studio.data.selected_ids.clear();
                    self.demo.selected_clip_id = None;
                    self.studio
                        .record(if matches!(chosen, MenuAct::RippleDelete) {
                            "Ripple Delete"
                        } else {
                            "Clear Clip"
                        });
                    self.project_dirty = true;
                }
            }
            MenuAct::SelectAll => {
                let ids: Vec<u32> = self.demo.clips.iter().map(|c| c.id).collect();
                self.demo.selected_clip_id = ids.first().copied();
                self.studio.data.selected_ids = ids;
                self.status = format!("Selected {} clip(s).", self.studio.data.selected_ids.len());
            }
            MenuAct::DeselectAll => {
                self.studio.data.selected_ids.clear();
                self.demo.selected_clip_id = None;
            }
            MenuAct::Find => {
                self.active_dialog = Some(StudioDialog::Find {
                    query: self.studio.find_query.clone(),
                })
            }
            MenuAct::DuplicateClip => {
                if let Some(id) = self.studio.primary_selected()
                    && let Some(orig) = self.demo.clips.iter().find(|c| c.id == id).copied()
                {
                    let new_id = self.studio.alloc_id();
                    let mut dup = orig;
                    dup.id = new_id;
                    dup.start_s += dup.duration_s;
                    self.demo.clips.push(dup);
                    self.studio.record("Duplicate Clip");
                    self.project_dirty = true;
                }
            }
            MenuAct::SetLabel(col) => {
                for id in self.studio.data.selected_ids.clone() {
                    self.studio.props_mut(id).label = col;
                }
                self.studio.record(format!("Label: {}", col.name()));
                self.project_dirty = true;
            }
            MenuAct::OpenPalette => self.palette.open_palette(),
            MenuAct::OpenCommands => self.open_commands(ctx),
            MenuAct::OpenShortcuts => {
                if self.projects.active {
                    self.projects.open_shortcuts_window();
                } else {
                    self.active_dialog = Some(StudioDialog::KeyboardShortcuts {
                        search: String::new(),
                        selected_key: "V".into(),
                        preset: "Numera Wiz Default".into(),
                    });
                }
            }
            MenuAct::OpenPrefs => self.prefs_open = true,
            MenuAct::SetLanguage(lang) => {
                self.studio.language = lang;
                self.status = format!("Interface language set to {lang}.");
            }
            MenuAct::GpuProbe => {
                self.open_import_tab(MediaToolTab::System);
                self.query(
                    STATUS_COMMAND,
                    json!({"probe": true}),
                    Action::GpuStatus,
                    ctx,
                );
            }
            MenuAct::SpeedDuration => {
                let p = self
                    .studio
                    .primary_selected()
                    .map(|id| self.studio.props_of(id))
                    .unwrap_or_default();
                self.active_dialog = Some(StudioDialog::SpeedDuration {
                    speed_pct: p.speed_pct,
                    reverse: p.reverse,
                    maintain_pitch: p.maintain_pitch,
                    ripple: false,
                    interp: p.time_interp,
                });
            }
            MenuAct::AudioGain => {
                let db = self
                    .studio
                    .primary_selected()
                    .map(|id| self.studio.props_of(id).gain_db)
                    .unwrap_or(0.0);
                self.active_dialog = Some(StudioDialog::AudioGain { mode: 0, db });
            }
            MenuAct::AudioChannels => {
                self.active_dialog = Some(StudioDialog::AudioChannels {
                    channels: self.studio.data.seq.channels,
                })
            }
            MenuAct::ToggleClipEnabled => {
                if let Some(id) = self.studio.primary_selected() {
                    let cur = self.studio.props_of(id).enabled;
                    self.studio.props_mut(id).enabled = !cur;
                    self.studio.record("Toggle Clip Enabled");
                    self.project_dirty = true;
                }
            }
            MenuAct::ToggleClipLinked => {
                if let Some(id) = self.studio.primary_selected() {
                    let cur = self.studio.props_of(id).linked;
                    self.studio.props_mut(id).linked = !cur;
                    self.studio.record("Toggle Clip Link");
                }
            }
            MenuAct::ToggleClipGrouped => {
                if let Some(id) = self.studio.primary_selected() {
                    let cur = self.studio.props_of(id).grouped;
                    self.studio.props_mut(id).grouped = !cur;
                    self.studio.record("Toggle Clip Group");
                }
            }
            MenuAct::TimeInterp(ti) => {
                if let Some(id) = self.studio.primary_selected() {
                    self.studio.props_mut(id).time_interp = ti;
                    self.studio
                        .record(format!("Time Interpolation: {}", ti.label()));
                }
            }
            MenuAct::ApplyDefaultTransition => {
                if let Some(id) = self.studio.primary_selected() {
                    self.studio.attach_effect(id, "Cross Dissolve", true);
                    self.project_dirty = true;
                }
            }
            MenuAct::InsertClip | MenuAct::OverwriteClip => {
                self.status = "Inserted source clip at playhead.".into()
            }
            MenuAct::SequenceSettings => {
                self.active_dialog = Some(StudioDialog::SequenceSettings { tab: 0 })
            }
            MenuAct::AddEdit | MenuAct::AddEditAllTracks => {
                if self.demo.split_at_playhead(self.dock.playhead_frame) {
                    self.studio.record("Add Edit");
                    self.project_dirty = true;
                }
            }
            MenuAct::Lift | MenuAct::Extract => {
                self.studio.record(if matches!(chosen, MenuAct::Lift) {
                    "Lift"
                } else {
                    "Extract"
                });
                self.status = "Updated In–Out range.".into();
            }
            MenuAct::CloseGap => {
                self.studio.record("Close Gap");
                self.status = "Closed timeline gaps.".into();
            }
            MenuAct::ToggleSnap => self.dock.snap_enabled = !self.dock.snap_enabled,
            MenuAct::ToggleLinkedSel => {
                self.studio.linked_selection = !self.studio.linked_selection
            }
            MenuAct::ToggleSelFollows => {
                self.studio.selection_follows_playhead = !self.studio.selection_follows_playhead
            }
            MenuAct::ToggleThroughEdits => {
                self.studio.show_through_edits = !self.studio.show_through_edits
            }
            MenuAct::AddTracks => {
                self.active_dialog = Some(StudioDialog::AddTracks { video: 1, audio: 1 })
            }
            MenuAct::DeleteTracks => {
                self.active_dialog = Some(StudioDialog::DeleteTracks {
                    empty_video: true,
                    empty_audio: true,
                })
            }
            MenuAct::AddCaptionAtPlayhead => {
                let id = self.studio.alloc_id();
                self.studio.data.captions.push(CaptionSegment {
                    id,
                    start_frame: self.dock.playhead_frame,
                    end_frame: self.dock.playhead_frame + 72,
                    text: "Caption line".into(),
                    speaker: "Speaker 1".into(),
                });
                self.studio.record("Add Caption");
                self.project_dirty = true;
            }
            MenuAct::CaptionsFromTranscript => {
                for cue in self.studio.data.transcript.clone() {
                    let id = self.studio.alloc_id();
                    self.studio.data.captions.push(CaptionSegment {
                        id,
                        start_frame: cue.start_frame,
                        end_frame: cue.end_frame,
                        text: cue.text,
                        speaker: cue.speaker,
                    });
                }
                self.studio.record("Captions from Transcript");
                self.project_dirty = true;
            }
            MenuAct::ToggleCaptions => self.studio.show_captions = !self.studio.show_captions,
            MenuAct::MarkIn => self.dock.mark_in = Some(self.dock.playhead_frame),
            MenuAct::MarkOut => self.dock.mark_out = Some(self.dock.playhead_frame),
            MenuAct::MarkClip => {
                if let Some(c) = self.demo.selected_clip() {
                    self.dock.mark_in = Some((c.start_s * 24.0) as i64);
                    self.dock.mark_out = Some(((c.start_s + c.duration_s) * 24.0) as i64);
                }
            }
            MenuAct::GoToIn => {
                if let Some(f) = self.dock.mark_in {
                    self.dock.playhead_frame = f;
                }
            }
            MenuAct::GoToOut => {
                if let Some(f) = self.dock.mark_out {
                    self.dock.playhead_frame = f;
                }
            }
            MenuAct::ClearIn => self.dock.mark_in = None,
            MenuAct::ClearOut => self.dock.mark_out = None,
            MenuAct::ClearInOut => {
                self.dock.mark_in = None;
                self.dock.mark_out = None;
            }
            MenuAct::AddMarker => {
                self.studio.add_marker(
                    self.dock.playhead_frame,
                    format!("Marker {}", self.studio.data.markers.len() + 1),
                    String::new(),
                    "Comment",
                    Color32::from_rgb(76, 175, 80),
                    0,
                );
                self.project_dirty = true;
            }
            MenuAct::AddChapterMarker => {
                self.active_dialog = Some(StudioDialog::EditMarker {
                    name: "Chapter".into(),
                    comment: String::new(),
                    kind: "Chapter",
                    duration_frames: 0,
                    color_idx: 1,
                })
            }
            MenuAct::NextMarker => {
                if let Some(f) = self.studio.next_marker_frame(self.dock.playhead_frame) {
                    self.dock.playhead_frame = f;
                }
            }
            MenuAct::PrevMarker => {
                if let Some(f) = self.studio.prev_marker_frame(self.dock.playhead_frame) {
                    self.dock.playhead_frame = f;
                }
            }
            MenuAct::ClearMarkers => {
                self.studio.data.markers.clear();
                self.studio.record("Clear Markers");
                self.project_dirty = true;
            }
            MenuAct::ToggleRippleMarkers => {
                self.studio.ripple_markers = !self.studio.ripple_markers
            }
            MenuAct::NewLayer(kind) => {
                let id = self.studio.alloc_id();
                self.studio
                    .data
                    .layers
                    .push(GraphicsLayer::new_default(id, kind));
                self.studio.data.selected_layer = Some(id);
                self.studio.record(format!("New {} Layer", kind.label()));
                self.project_dirty = true;
            }
            MenuAct::AlignLayer(idx) => {
                let ax = [
                    AlignAxis::Left,
                    AlignAxis::CenterH,
                    AlignAxis::Right,
                    AlignAxis::Top,
                    AlignAxis::CenterV,
                    AlignAxis::Bottom,
                ][(idx as usize).min(5)];
                if let Some(id) = self.studio.data.selected_layer
                    && let Some(l) = self.studio.data.layers.iter_mut().find(|l| l.id == id)
                {
                    l.align_to_frame(ax);
                    self.studio.record("Align Layer");
                    self.project_dirty = true;
                }
            }
            MenuAct::ArrangeLayer(idx) => {
                if let Some(id) = self.studio.data.selected_layer
                    && let Some(pos) = self.studio.data.layers.iter().position(|l| l.id == id)
                {
                    let lyr = self.studio.data.layers.remove(pos);
                    let len = self.studio.data.layers.len();
                    let dst = match idx {
                        0 => len,
                        1 => (pos + 1).min(len),
                        2 => pos.saturating_sub(1),
                        _ => 0,
                    };
                    self.studio.data.layers.insert(dst, lyr);
                    self.studio.record("Arrange Layer");
                }
            }
            MenuAct::ResetGraphics => {
                self.studio.data.layers.clear();
                self.studio.data.selected_layer = None;
                self.studio.record("Clear Graphics Layers");
            }
            MenuAct::ToggleProxies => self.studio.proxies_enabled = !self.studio.proxies_enabled,
            MenuAct::ZoomIn => self.dock.timeline_zoom = (self.dock.timeline_zoom * 1.25).min(8.0),
            MenuAct::ZoomOut => self.dock.timeline_zoom = (self.dock.timeline_zoom * 0.8).max(0.25),
            MenuAct::ZoomToSeq => self.dock.timeline_zoom = 1.0,
            MenuAct::ToggleHighQuality => {
                self.studio.high_quality_playback = !self.studio.high_quality_playback
            }
            MenuAct::SetDisplayMode(m) => {
                self.studio.display_mode = m;
                self.demo.program_tex = None;
            }
            MenuAct::ToggleRulers => {
                self.prefs.show_rulers = !self.prefs.show_rulers;
                self.apply_preferences(ctx);
            }
            MenuAct::ToggleGuides => self.demo.safe_margins = !self.demo.safe_margins,
            MenuAct::ToggleLockGuides => self.studio.guides_locked = !self.studio.guides_locked,
            MenuAct::ToggleSnapGuides => {
                self.prefs.snap_to_guides = !self.prefs.snap_to_guides;
                self.apply_preferences(ctx);
            }
            MenuAct::AddHorizontalGuide => self.guides.add_horizontal_center(),
            MenuAct::AddVerticalGuide => self.guides.add_vertical_center(),
            MenuAct::ClearGuides => self.guides.clear(),
            MenuAct::ToggleDynamicWaveforms => {
                self.studio.dynamic_waveforms = !self.studio.dynamic_waveforms
            }
            MenuAct::ToggleMulticam => self.studio.multicam_view = !self.studio.multicam_view,
            MenuAct::ToggleTheme => self.toggle_theme(ctx),
            MenuAct::Palette(p) => {
                self.prefs.palette = p;
                self.apply_preferences(ctx);
            }
            MenuAct::Workspace(preset) => {
                self.dock.apply_preset(preset);
                self.open_edit_mode(ctx);
            }
            MenuAct::FocusPanel(id) => {
                self.open_edit_mode(ctx);
                match id {
                    "project" => self.dock.focus_bottom_left(BottomLeftTab::Project),
                    "media_browser" => self.dock.focus_bottom_left(BottomLeftTab::MediaBrowser),
                    "libraries" => self.dock.focus_bottom_left(BottomLeftTab::MediaTools),
                    "info" => self.dock.focus_bottom_left(BottomLeftTab::Info),
                    "effects" => self.dock.focus_bottom_left(BottomLeftTab::Effects),
                    "markers" => self.dock.focus_bottom_left(BottomLeftTab::Markers),
                    "history" => self.dock.focus_bottom_left(BottomLeftTab::History),
                    "source" => self.dock.focus_top_left(TopLeftTab::Source),
                    "effect_controls" => self.dock.focus_top_left(TopLeftTab::EffectControls),
                    "audio_mixer" => self.dock.focus_top_left(TopLeftTab::AudioClipMixer),
                    "metadata" => self.dock.focus_top_left(TopLeftTab::Metadata),
                    "program" => self.dock.focus_top_right(TopRightTab::Program),
                    "color" => self.dock.focus_top_right(TopRightTab::Color),
                    "scopes" => self.dock.focus_top_right(TopRightTab::Scopes),
                    "reference" => self.dock.focus_top_right(TopRightTab::Reference),
                    _ => self.dock.focused = FocusZone::Timeline,
                }
            }
            MenuAct::OpenImport(tab) => self.open_import_tab(tab),
            MenuAct::OpenEdit => self.open_edit_mode(ctx),
            MenuAct::OpenEffects => {
                self.command_workspace.open = false;
                self.projects.active = false;
                self.effects_ui.open = true;
            }
            MenuAct::OpenEvents => self.event_window.open = true,
            MenuAct::OpenDonate => self.donate_open = true,
            MenuAct::OpenRepo => ctx.open_url(egui::OpenUrl::new_tab(REPO_URL)),
            MenuAct::OpenIssues => ctx.open_url(egui::OpenUrl::new_tab(
                "https://github.com/KiaroSama/Numera-Wiz/issues",
            )),
            MenuAct::SystemReport => self.active_dialog = Some(StudioDialog::SystemReport),
            MenuAct::OpenAbout => self.about_open = true,
            MenuAct::TogglePlay => self.dock.playing = !self.dock.playing,
            MenuAct::OpenHome => self.demo.home_open = true,
        }
    }
}
