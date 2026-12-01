//! Native and browser share these controls; projections, never optimistic edits, draw the view.
mod edit;
pub(super) mod effects;
mod transitions;
use super::forms::ExactForm;
use super::*;
use nw_domain::shortcuts::Action as EditKey;

fn number(ui: &mut egui::Ui, label: &str, value: &mut String, width: f32) {
    ui.label(label);
    let response = ui.add(
        egui::TextEdit::singleline(value)
            .char_limit(20)
            .desired_width(width),
    );
    if response.gained_focus() {
        response.scroll_to_me(Some(egui::Align::Center));
    }
}
pub(super) fn rational(ui: &mut egui::Ui, label: &str, value: &mut ExactForm) {
    ui.horizontal(|ui| {
        number(ui, label, &mut value.num, 70.0);
        ui.label("/");
        number(ui, "", &mut value.den, 70.0);
    });
}
fn short(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}
fn page_label<T>(page: &Page<T>) -> String {
    format!(
        "{} rows shown · {} {}",
        page.items.len(),
        page.total,
        if page.accuracy == "exact" {
            "total"
        } else {
            "or more"
        }
    )
}

fn adjacent_edit(
    group: &Group,
    at: Rational,
    forward: bool,
    any_track: bool,
) -> Result<Option<Rational>, &'static str> {
    if any_track && !group.view.show_lanes {
        return Err("Show track lanes to navigate edit points on every track.");
    }
    let track_id = group
        .view
        .track
        .as_deref()
        .filter(|_| group.track.is_some());
    if !any_track && track_id.is_none() {
        return Err("Select a timeline track.");
    }
    let range = group.view.range;
    let viewport = &group.viewport;
    if viewport.next.is_some()
        || viewport.accuracy != "exact"
        || viewport.items.len() != viewport.total
    {
        return Err("Apply a smaller visible range to navigate edit points.");
    }
    if at < range.start || at >= range.end {
        return Err("Set the playhead inside the captured range to navigate edit points.");
    }
    let mut target: Option<Rational> = None;
    for clip in &viewport.items {
        if !any_track && Some(clip.track_id.as_str()) != track_id && group.view.show_lanes {
            continue;
        }
        if (!any_track && Some(clip.track_id.as_str()) != track_id)
            || clip.duration <= Rational::ZERO
        {
            return Err("Refresh the timeline before navigating edit points.");
        }
        let end = clip
            .sequence_start
            .checked_add(clip.duration)
            .map_err(|_| "Refresh the timeline before navigating edit points.")?;
        for edge in [clip.sequence_start, end] {
            if edge < range.start || edge >= range.end {
                continue;
            }
            if forward && edge > at {
                target = Some(target.map_or(edge, |current| current.min(edge)));
            } else if !forward && edge < at {
                target = Some(target.map_or(edge, |current| current.max(edge)));
            }
        }
    }
    Ok(target)
}

impl WizApp {
    pub(crate) fn project_workspace(&mut self, ui: &mut egui::Ui) {
        self.load_retained_project_shortcuts(ui.ctx());
        self.project_history_keys(ui.ctx());
        let escape = self.projects.shortcuts.editor_input_available(ui.ctx())
            && ui
                .ctx()
                .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if escape {
            if self.projects.shortcuts.open {
                self.projects.shortcuts.open = false;
            } else if self.projects.sequence_form || self.projects.source_form {
                if self.projects.source_form {
                    self.stop_project_playback();
                }
                self.projects.sequence_form = false;
                self.projects.source_form = false;
            } else if !ui.ctx().text_edit_focused() && self.request_idle() {
                if self.projects.group.is_some() {
                    self.project_navigate(Navigation::Catalog, ui.ctx());
                } else {
                    self.leave_projects(ui.ctx());
                }
            }
        }
        if self.projects.group.is_none() {
            egui::CentralPanel::default().show(ui, |ui| self.project_catalog_ui(ui));
        } else {
            egui::Panel::bottom("project-status")
                .default_size(96.0)
                .show(ui, |ui| self.project_status(ui));
            egui::Panel::left("project-bins")
                .default_size(250.0)
                .resizable(true)
                .show(ui, |ui| self.project_bins(ui));
            egui::Panel::right("project-details")
                .default_size(350.0)
                .resizable(true)
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("project-details-scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| self.project_details(ui));
                });
            egui::CentralPanel::default().show(ui, |ui| self.project_timeline(ui));
        }
        self.project_sequence_window(ui.ctx());
        self.project_source_window(ui.ctx());
        self.project_shortcut_settings(ui.ctx());
    }

    fn project_history_keys(&mut self, ctx: &egui::Context) {
        if !self.project_ready()
            || self.projects.sequence_form
            || self.projects.source_form
            || !self.projects.shortcuts.allows_keys(ctx)
        {
            return;
        }
        let group = self.projects.group.as_ref().expect("Ready project");
        if group.summary["history"]["can_undo"] == true
            && self.projects.shortcuts.pressed(ctx, EditKey::Undo)
        {
            self.mutate_project("history.undo", json!({}), ctx);
        } else if group.summary["history"]["can_redo"] == true
            && self.projects.shortcuts.pressed(ctx, EditKey::Redo)
        {
            self.mutate_project("history.redo", json!({}), ctx);
        }
    }

    pub(super) fn timeline_keys(&mut self, ui: &egui::Ui, group: &Group) {
        let ctx = ui.ctx();
        if let Some(position) = ui.input(|input| {
            input
                .pointer
                .any_pressed()
                .then(|| input.pointer.interact_pos())
                .flatten()
        }) {
            self.projects.timeline_key_scope = ui.max_rect().contains(position);
        }
        if !self.projects.timeline_key_scope
            || !self.project_ready()
            || self.projects.sequence_form
            || self.projects.source_form
            || !self.projects.shortcuts.allows_keys(ctx)
        {
            return;
        }
        let can_lift = self.has_project_clip_selection(group)
            || (group.clip.as_ref().is_some_and(|clip| !clip.locked)
                && group.track.as_ref().is_some_and(|track| !track.locked));
        if self.projects.shortcuts.pressed(ctx, EditKey::CopyClips) {
            self.project_copy_clips(ctx);
            return;
        }
        if self.projects.shortcuts.pressed(ctx, EditKey::PasteClips) {
            self.project_duplicate_clips(true, ctx);
            return;
        }
        if can_lift
            && (self.projects.shortcuts.pressed(ctx, EditKey::Lift)
                || self.projects.shortcuts.pressed(ctx, EditKey::LiftDelete))
        {
            self.project_edit_clips(ClipEdit::Lift, ctx);
            return;
        }
        for edit in [
            EditKey::MoveLeft,
            EditKey::MoveRight,
            EditKey::MoveLeftFive,
            EditKey::MoveRightFive,
            EditKey::SlipLeft,
            EditKey::SlipRight,
            EditKey::SlipLeftFive,
            EditKey::SlipRightFive,
            EditKey::TrackUp,
            EditKey::TrackDown,
        ] {
            if self.projects.shortcuts.pressed(ctx, edit) {
                self.nudge_project_clips(edit, group, ctx);
                return;
            }
        }
        if let Some(sequence) = &group.sequence {
            for (key, frames) in [
                (EditKey::BackFrame, -1),
                (EditKey::ForwardFrame, 1),
                (EditKey::BackFiveFrames, -5),
                (EditKey::ForwardFiveFrames, 5),
            ] {
                if self.projects.shortcuts.pressed(ctx, key) {
                    if let Ok(at) = self
                        .projects
                        .forms
                        .preview_at
                        .stepped_frame(sequence.settings.frame_rate, frames)
                    {
                        self.set_project_playhead(at);
                    }
                    return;
                }
            }
        }
        for (key, end) in [
            (EditKey::SelectedStart, false),
            (EditKey::SelectedEnd, true),
        ] {
            if self.projects.shortcuts.pressed(ctx, key) {
                match self.selected_clip_edge(group, end) {
                    Ok(Some(at)) => self.set_project_playhead(at),
                    Ok(None) => {}
                    Err(message) => self.status = message.into(),
                }
                return;
            }
        }
        let Ok(at) = self.projects.forms.preview_at.value() else {
            return;
        };
        for (key, forward, any_track) in [
            (EditKey::NextEdit, true, false),
            (EditKey::PreviousEdit, false, false),
            (EditKey::NextAnyEdit, true, true),
            (EditKey::PreviousAnyEdit, false, true),
        ] {
            if self.projects.shortcuts.pressed(ctx, key) {
                self.seek_timeline_edit(group, at, forward, any_track);
                return;
            }
        }
        let Some(clip) = group.viewport.items.iter().find(|clip| {
            Some(clip.track_id.as_str()) == group.view.track.as_deref()
                && clip.sequence_start <= at
                && clip
                    .sequence_start
                    .checked_add(clip.duration)
                    .is_ok_and(|end| at < end)
        }) else {
            return;
        };
        if self
            .projects
            .shortcuts
            .pressed(ctx, EditKey::SelectAtPlayhead)
        {
            let mut view = group.view.clone();
            view.clip = Some(clip.id.to_string());
            self.project_reselect(view, ctx);
        } else if clip.sequence_start < at
            && group.track.as_ref().is_some_and(|track| {
                !track.locked && nw_domain::projects::grid_tick(at, track.grid).is_ok()
            })
            && self
                .projects
                .shortcuts
                .pressed(ctx, EditKey::SplitAtPlayhead)
        {
            self.mutate_project(
                "clips.split",
                json!({"clip_id":clip.id,"at_sequence":at,"link_policy":"expand"}),
                ctx,
            );
        }
    }

    fn seek_timeline_edit(&mut self, group: &Group, at: Rational, forward: bool, any_track: bool) {
        match adjacent_edit(group, at, forward, any_track) {
            Ok(Some(point)) => self.set_project_playhead(point),
            Ok(None) => {
                self.status = if forward {
                    "No later edit point in the captured range."
                } else {
                    "No earlier edit point in the captured range."
                }
                .into();
            }
            Err(message) => self.status = message.into(),
        }
    }

    fn project_status(&mut self, ui: &mut egui::Ui) {
        ui.label(if self.waiting {
            "Working with the project owner…"
        } else {
            &self.status
        });
        if let Some(accepted) = &self.projects.acceptance {
            ui.small(accepted);
        }
        if self.projects.stale && self.projects.group.is_some() {
            ui.colored_label(
                egui::Color32::YELLOW,
                "Stale captured view — Refresh before another edit.",
            );
        }
        if let Some(error) = &self.error {
            ui.colored_label(egui::Color32::from_rgb(237, 143, 112), error);
        }
        if !self.waiting && self.pending.is_some() && ui.button("Retry exact request").clicked() {
            self.retry_pending(ui.ctx());
        }
        if self.projects.terminal_failure && !self.projects.handles.is_empty() {
            ui.small(format!(
                "{} captured handle(s): retirement unconfirmed. Cleanup remains available.",
                self.projects.handles.len()
            ));
        }
        ui.horizontal(|ui| {
            ui.small("Accepted cleanup jobs continue in the background.");
            if !self.projects.sequence_form
                && !self.projects.source_form
                && ui.small_button("Keyboard shortcuts").clicked()
            {
                self.projects.shortcuts.open = true;
            }
        });
    }
    fn project_catalog_ui(&mut self, ui: &mut egui::Ui) {
        ui.heading("Projects");
        ui.label("Open a readable project or create a named project.");
        let idle = self.request_idle()
            && self.projects.navigation.is_none()
            && self.projects.staging.is_none();
        ui.add_enabled_ui(idle, |ui| {
            ui.horizontal(|ui| {
                ui.label("Project name");
                let name = ui.add(
                    egui::TextEdit::singleline(&mut self.projects.forms.project_name)
                        .id(egui::Id::unique("project-name"))
                        .char_limit(128)
                        .desired_width(320.0),
                );
                if self.projects.focus_catalog {
                    name.request_focus();
                    self.projects.focus_catalog = false;
                }
                if ui.button("Create project").clicked() {
                    self.create_project(ui.ctx());
                }
                if ui.button("Refresh projects").clicked() {
                    self.project_navigate(Navigation::Catalog, ui.ctx());
                }
            });
        });
        ui.separator();
        let mut open = None;
        egui::ScrollArea::vertical()
            .id_salt("project-catalog")
            .max_height((ui.available_height() - 160.0).max(100.0))
            .show(ui, |ui| {
                for project in &self.projects.catalog {
                    ui.group(|ui| {
                        if ui
                            .add_enabled(idle, egui::Button::new(format!("Open {}", project.name)))
                            .clicked()
                        {
                            open = Some(project.id.to_string());
                        }
                        ui.small(format!(
                            "{} · revision {} · schema {} / envelope {}",
                            project.id,
                            project.revision.0,
                            project.schema_major,
                            project.envelope_version
                        ));
                        if matches!(
                            project.compatibility,
                            nw_domain::projects::views::ProjectCompatibility::ReadOnlyUnsupported
                        ) {
                            ui.label("Common header readable; content format unsupported.");
                        }
                    });
                }
                if self.projects.catalog.is_empty() {
                    ui.label("No readable projects in this catalog.");
                }
            });
        if let Some(id) = open {
            self.project_navigate(Navigation::Open(Box::new(View::new(id))), ui.ctx());
        }
        ui.separator();
        self.project_status(ui);
    }
    fn project_bins(&mut self, ui: &mut egui::Ui) {
        let Some(group) = self.projects.group.clone() else {
            return;
        };
        let idle = self.request_idle();
        let ready = self.project_ready();
        ui.heading(group.summary["name"].as_str().unwrap_or("Project"));
        ui.small(format!("Revision {}", group.key.revision));
        let query = ui
            .horizontal(|ui| {
                if ui
                    .add_enabled(idle, egui::Button::new("Projects catalog"))
                    .clicked()
                {
                    self.project_navigate(Navigation::Catalog, ui.ctx());
                }
                if ui.add_enabled(idle, egui::Button::new("Refresh")).clicked() {
                    self.project_refresh(ui.ctx());
                }
                ui.add_enabled_ui(ready, |ui| {
                    ui.menu_button("Search", |ui| {
                        let input = ui.add(
                            egui::TextEdit::singleline(&mut self.projects.bin_query_input)
                                .hint_text("Search names in this bin")
                                .desired_width(160.0)
                                .char_limit(128),
                        );
                        let enter = input.lost_focus()
                            && ui.input(|input| input.key_pressed(egui::Key::Enter));
                        if ui.button("Apply").clicked() || enter {
                            ui.close();
                            return Some(self.projects.bin_query_input.clone());
                        }
                        if ui
                            .add_enabled(
                                group.view.bin_query.is_some()
                                    || !self.projects.bin_query_input.is_empty(),
                                egui::Button::new("Clear search"),
                            )
                            .clicked()
                        {
                            ui.close();
                            return Some(String::new());
                        }
                        None
                    })
                    .inner
                    .flatten()
                })
                .inner
            })
            .inner;
        if let Some(query) = query {
            self.project_search_bin((!query.is_empty()).then_some(query), ui.ctx());
            return;
        }
        if self.project_asset_search(ui, &group, ready) {
            return;
        }
        ui.separator();
        ui.strong("Bins and sequences");
        if let Some(query) = &group.view.bin_query {
            ui.small(format!("Matching names: {query}"));
        }
        if group.view.asset_filter.is_some() {
            ui.small(if group.view.filter_all_bins {
                "Filtered project items"
            } else {
                "Filtered bin items"
            });
        }
        ui.small(page_label(&group.bins));
        if (group.view.bin_query.is_some() || group.view.asset_filter.is_some())
            && group.bins.items.is_empty()
        {
            ui.small(if group.bins.next.is_some() {
                "No matching items on this page."
            } else if group.bins.total == 0 {
                "No matching items."
            } else {
                "No more matching items."
            });
        }
        let root_clicked = ui
            .horizontal(|ui| {
                let root = ui
                    .add_enabled(ready, egui::Button::new("Root bin"))
                    .clicked();
                if let Some(parent) = group.view.bin.as_deref() {
                    ui.add_enabled_ui(ready, |ui| {
                        ui.menu_button("New bin", |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.projects.forms.bin_name)
                                    .hint_text("Bin name")
                                    .char_limit(128),
                            );
                            if ui.button("Create bin").clicked() {
                                let name = &self.projects.forms.bin_name;
                                match nw_domain::projects::label(name) {
                                    Ok(()) => {
                                        self.mutate_project(
                                            "bins.add",
                                            json!({"parent_id":parent,"name":name}),
                                            ui.ctx(),
                                        );
                                        self.projects.forms.bin_name.clear();
                                        ui.close();
                                    }
                                    Err(error) => self.error = Some(error.message),
                                }
                            }
                        });
                    });
                }
                root
            })
            .inner;
        if root_clicked {
            let mut view = group.view.clone();
            view.bin = None;
            view.bin_query = None;
            view.asset_filter = None;
            view.filter_all_bins = false;
            self.project_reselect(view, ui.ctx());
            return;
        }
        let mut selection = None;
        let mut scene_placement = None;
        egui::ScrollArea::vertical()
            .id_salt("project-bin-page")
            .max_height(200.0)
            .show(ui, |ui| {
                for item in &group.bins.items {
                    let active = Some(item.id.as_str()) == group.view.sequence.as_deref();
                    if ui
                        .add_enabled(
                            ready && matches!(item.kind.as_str(), "bin" | "sequence"),
                            egui::Button::new(format!("{} · {}", item.name, item.kind))
                                .selected(active),
                        )
                        .clicked()
                    {
                        selection = Some((item.id.to_string(), item.kind.clone()));
                    }
                    ui.small(item.id.as_str());
                    if let Some(range) = &item.scene_range {
                        ui.horizontal_wrapped(|ui| {
                            ui.small(format!(
                                "Source [{}, {}) s",
                                exact(range.start),
                                exact(range.end)
                            ));
                            if ready
                                && let (Some(track), Some(sequence), Ok(at)) = (
                                    group.track.as_ref(),
                                    group.sequence.as_ref(),
                                    self.projects.forms.preview_at.value(),
                                )
                                && !track.locked
                                && !sequence.locked
                                && track.kind == TrackKind::Video
                                && ui.button("Place at program time").clicked()
                            {
                                scene_placement = Some(
                                    json!({"subclip_id":item.id,"sequence_id":track.sequence_id,
                                    "track_id":group.view.track,"sequence_start":at}),
                                );
                            }
                        });
                    }
                }
            });
        if let Some(params) = scene_placement {
            self.mutate_project(nw_domain::scene_analysis::PLACE_COMMAND, params, ui.ctx());
            return;
        }
        if let Some((id, kind)) = selection {
            let mut view = group.view.clone();
            if kind == "bin" {
                view.bin = Some(id);
                view.bin_query = None;
                view.asset_filter = None;
                view.filter_all_bins = false;
            } else {
                view.sequence = Some(id);
                view.track = None;
                view.clip = None;
            }
            self.project_reselect(view, ui.ctx());
        }
        if group.bins.next.is_some()
            && ui
                .add_enabled(ready, egui::Button::new("Next bin page"))
                .clicked()
        {
            self.project_next_page(Phase::NextBin, ui.ctx());
        }
        if ui
            .add_enabled(ready, egui::Button::new("New sequence"))
            .clicked()
        {
            self.projects.source_form = false;
            self.projects.sequence_form = true;
            self.projects.focus_sequence = true;
        }
        ui.separator();
        ui.strong("Tracks");
        ui.small(page_label(&group.tracks));
        let mut selected_track = None;
        egui::ScrollArea::vertical()
            .id_salt("project-track-page")
            .show(ui, |ui| {
                for track in &group.tracks.items {
                    if ui
                        .add_enabled(
                            ready,
                            egui::Button::new(format!("{} · {:?}", track.name, track.kind))
                                .selected(Some(track.id.as_str()) == group.view.track.as_deref()),
                        )
                        .clicked()
                    {
                        selected_track = Some(track.id.to_string());
                    }
                    ui.small(format!("{} · {} clips", track.id, track.clip_count));
                }
            });
        if let Some(track) = selected_track {
            let mut view = group.view.clone();
            view.track = Some(track);
            view.clip = None;
            self.project_reselect(view, ui.ctx());
        }
        if group.tracks.next.is_some()
            && ui
                .add_enabled(ready, egui::Button::new("Next tracks page"))
                .clicked()
        {
            self.project_next_page(Phase::NextTracks, ui.ctx());
        }
        if let Some(track) = group
            .tracks
            .items
            .iter()
            .find(|track| Some(track.id.as_str()) == group.view.track.as_deref())
        {
            let label = if track.enabled {
                "Disable track"
            } else {
                "Enable track"
            };
            if ui
                .add_enabled(ready && !track.locked, egui::Button::new(label))
                .clicked()
            {
                self.mutate_project(
                    "tracks.set_enabled",
                    json!({"track_id":track.id,"enabled":!track.enabled}),
                    ui.ctx(),
                );
            }
            let lock_label = if track.locked {
                "Unlock track"
            } else {
                "Lock track"
            };
            if ui
                .add_enabled(ready, egui::Button::new(lock_label))
                .clicked()
            {
                self.mutate_project(
                    "tracks.set_locked",
                    json!({"track_id":track.id,"locked":!track.locked}),
                    ui.ctx(),
                );
            }
            if track.kind == TrackKind::Audio {
                ui.collapsing("Track gain", |ui| {
                    ui.label(format!("Committed gain {:.2} dB", f64::from(track.gain_centidb) / 100.0));
                    ui.add_enabled_ui(ready && !track.locked, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Hundredths of a dB");
                            ui.add(egui::DragValue::new(&mut self.projects.forms.track_gain_centidb)
                                .range(nw_domain::projects::MIN_TRACK_GAIN_CENTIDB..=nw_domain::projects::MAX_TRACK_GAIN_CENTIDB));
                            if ui.button("Set track gain").clicked() {
                                self.mutate_project("mixer.set_track_gain", json!({
                                    "track_id":track.id,"gain_centidb":self.projects.forms.track_gain_centidb
                                }), ui.ctx());
                            }
                        });
                    });
                });
            }
        }
        self.project_notes(ui, &group);
        self.project_captions_controls(ui, &group);
        self.bin_rename_control(ui, &group, ready);
    }
    fn project_timeline(&mut self, ui: &mut egui::Ui) {
        let Some(group) = self.projects.group.clone() else {
            return;
        };
        self.update_live_viewport(&group, ui.ctx());
        self.timeline_keys(ui, &group);
        let ready = self.project_ready();
        ui.heading("Sequence");
        if let Some(sequence) = &group.sequence {
            ui.label(format!(
                "{} × {} · {} fps · {} Hz · {}",
                sequence.settings.width,
                sequence.settings.height,
                exact(sequence.settings.frame_rate),
                sequence.settings.sample_rate,
                sequence.settings.audio_layout
            ));
        } else {
            ui.label("Create or select a sequence to work with tracks and clips.");
        }
        if let Some(track) = &group.track {
            ui.label(format!(
                "Selected {:?} track · grid rate {} · {} clips",
                track.kind,
                exact(track.grid),
                track.clip_count
            ));
        }
        let mut toggle_lanes = false;
        ui.add_enabled_ui(ready, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        group.sequence.is_some()
                            && group.track.as_ref().is_some_and(|track| !track.locked),
                        egui::Button::new("Place source…"),
                    )
                    .clicked()
                {
                    self.projects.sequence_form = false;
                    self.projects.source_form = true;
                }
                if ui
                    .add_enabled(
                        group.summary["history"]["can_undo"] == true,
                        egui::Button::new("Undo"),
                    )
                    .on_hover_text("Command/Ctrl+Z")
                    .clicked()
                {
                    self.mutate_project("history.undo", json!({}), ui.ctx());
                }
                if ui
                    .add_enabled(
                        group.summary["history"]["can_redo"] == true,
                        egui::Button::new("Redo"),
                    )
                    .on_hover_text("Command/Ctrl+Shift+Z")
                    .clicked()
                {
                    self.mutate_project("history.redo", json!({}), ui.ctx());
                }
                let label = if group.view.show_lanes {
                    "Single track"
                } else {
                    "Track lanes"
                };
                toggle_lanes = ui
                    .add_enabled(group.sequence.is_some(), egui::Button::new(label))
                    .clicked();
            });
            ui.collapsing("Visible sequence range (exact seconds)", |ui| {
                rational(ui, "Start", &mut self.projects.forms.viewport_start);
                rational(ui, "End", &mut self.projects.forms.viewport_end);
                if ui.button("Apply visible range").clicked() {
                    match self.projects.forms.range() {
                        Ok(range) => {
                            self.stop_live_viewport();
                            let mut view = group.view.clone();
                            view.range = range;
                            view.clip = None;
                            self.project_reselect(view, ui.ctx());
                        }
                        Err(error) => self.error = Some(error),
                    }
                }
                if let Some(sequence) = &group.view.sequence {
                    let all_tracks: Vec<_> = group
                        .tracks
                        .items
                        .iter()
                        .map(|track| track.id.as_str())
                        .collect();
                    let complete = group.tracks.next.is_none()
                        && group.tracks.accuracy == "exact"
                        && group.tracks.total == all_tracks.len()
                        && (1..=16).contains(&all_tracks.len());
                    let selected = group
                        .view
                        .track
                        .as_deref()
                        .filter(|_| group.track.is_some());
                    if let Some(track) = selected
                        && ui.button("Close gap on selected track").clicked()
                    {
                        self.close_timeline_gap(sequence, &[track], ui.ctx());
                    }
                    if complete
                        && all_tracks.len() > 1
                        && ui.button("Close gap across all tracks").clicked()
                    {
                        self.close_timeline_gap(sequence, &all_tracks, ui.ctx());
                    }
                }
                self.live_viewport_controls(ui, &group);
            });
        });
        if toggle_lanes {
            self.toggle_project_lanes(ui.ctx());
            return;
        }
        ui.separator();
        ui.label(format!(
            "Captured range [{}, {}) seconds",
            exact(group.view.range.start),
            exact(group.view.range.end)
        ));
        ui.small(page_label(&group.viewport));
        if group.view.show_lanes {
            self.track_lanes(ui, &group);
            if group.viewport.next.is_some()
                && ui
                    .add_enabled(ready, egui::Button::new("Next viewport page"))
                    .clicked()
            {
                self.project_next_page(Phase::NextViewport, ui.ctx());
            }
            return;
        }
        let start =
            group.view.range.start.numerator() as f64 / group.view.range.start.denominator() as f64;
        let end =
            group.view.range.end.numerator() as f64 / group.view.range.end.denominator() as f64;
        let mut selected = None;
        egui::ScrollArea::vertical()
            .id_salt("project-viewport")
            .show(ui, |ui| {
                for clip in &group.viewport.items {
                    let Ok(clip_end) = clip.sequence_start.checked_add(clip.duration) else {
                        ui.label("Invalid projected interval; Refresh required.");
                        continue;
                    };
                    let active = Some(clip.id.as_str()) == group.view.clip.as_deref();
                    let label = format!(
                        "Clip {} · [{}, {})",
                        short(clip.id.as_str()),
                        exact(clip.sequence_start),
                        exact(clip_end)
                    );
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(ready, egui::Button::new(&label).selected(active))
                            .clicked()
                        {
                            selected = Some(clip.id.to_string());
                        }
                        // Keep the original row height and inspection target. The
                        // compact seed control is separate from primary inspection.
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let mut seed =
                                self.projects
                                    .clip_selection
                                    .as_ref()
                                    .is_some_and(|selection| {
                                        selection.matches(&group)
                                            && selection.seeds.contains(clip.id.as_str())
                                    });
                            if ui
                                .add_enabled(ready, egui::Checkbox::new(&mut seed, "Select"))
                                .changed()
                            {
                                self.project_toggle_clip_seed(clip.id.as_str());
                            }
                        });
                    });
                    ui.small(clip.id.as_str());
                    let (response, painter) = ui.allocate_painter(
                        egui::vec2(ui.available_width(), 34.0),
                        egui::Sense::hover(),
                    );
                    painter.rect_filled(
                        response.rect,
                        egui::CornerRadius::same(2),
                        egui::Color32::from_rgb(14, 14, 14),
                    );
                    let a = clip.sequence_start.numerator() as f64
                        / clip.sequence_start.denominator() as f64;
                    let b = clip_end.numerator() as f64 / clip_end.denominator() as f64;
                    let x = |time: f64| {
                        response.rect.left()
                            + (((time - start) / (end - start)).clamp(0.0, 1.0) as f32)
                                * response.rect.width()
                    };
                    let rect = egui::Rect::from_min_max(
                        egui::pos2(x(a), response.rect.top() + 3.0),
                        egui::pos2(x(b).max(x(a) + 2.0), response.rect.bottom() - 3.0),
                    );
                    painter.rect_filled(
                        rect,
                        egui::CornerRadius::same(3),
                        if active {
                            egui::Color32::from_rgb(47, 107, 223)
                        } else {
                            egui::Color32::from_rgb(66, 86, 115)
                        },
                    );
                    let hit = ui.interact(
                        rect,
                        ui.scope_id().with(("project-clip", clip.id.as_str())),
                        egui::Sense::click(),
                    );
                    if ready && hit.clicked() {
                        selected = Some(clip.id.to_string());
                    }
                    if let Some(track) = &group.track
                        && let Ok(tick) =
                            nw_domain::projects::grid_tick(clip.sequence_start, track.grid)
                    {
                        ui.small(format!("Start tick {tick} at rate {}", exact(track.grid)));
                    }
                }
                if group.viewport.items.is_empty() {
                    ui.label("No clips in this captured track range.");
                }
            });
        if let Some(clip) = selected {
            let mut view = group.view.clone();
            view.clip = Some(clip);
            self.project_reselect(view, ui.ctx());
        }
        if group.viewport.next.is_some()
            && ui
                .add_enabled(ready, egui::Button::new("Next viewport page"))
                .clicked()
        {
            self.project_next_page(Phase::NextViewport, ui.ctx());
        }
    }
    fn close_timeline_gap(&mut self, sequence: &str, tracks: &[&str], ctx: &egui::Context) {
        match self.projects.forms.range() {
            Ok(range) => self.mutate_project(
                "timeline.remove_gap",
                json!({"sequence_id":sequence,"track_ids":tracks,"range":range}),
                ctx,
            ),
            Err(error) => self.error = Some(error),
        }
    }

    fn timeline_markers(&mut self, ui: &mut egui::Ui, group: &Group) {
        let Some(sequence) = &group.view.sequence else {
            return;
        };
        ui.collapsing("Timeline markers", |ui| {
            let idle = self.request_idle() && !self.projects.stale;
            if let Some(clip) = &group.view.clip
                && group.track.as_ref().is_some_and(|track| track.kind == TrackKind::Audio)
                && group.source.as_ref().is_some_and(|source| source["asset_id"].is_string())
                && ui.add_enabled(idle, egui::Button::new("Read WAVE cues in selected clip")).clicked()
            {
                self.query_with_project(
                    "markers.wave_projection",
                    json!({"clip_id":clip,"revision":group.key.revision}),
                    Some(ProjectRef { id: group.key.project.clone(), expected_revision: None }),
                    self.project_action(Phase::WaveProjection),
                    ui.ctx(),
                );
            }
            if let Some(projection) = &self.projects.wave_projection {
                if projection.cues.is_empty() {
                    ui.label("No WAVE cues in this clip");
                }
                egui::ScrollArea::vertical().id_salt("project_wave_cues").max_height(144.0)
                    .show(ui, |ui| {
                        for cue in &projection.cues {
                            let position = if cue.sequence_start == cue.sequence_end {
                                exact(cue.sequence_start)
                            } else {
                                format!("{} to {}", exact(cue.sequence_start), exact(cue.sequence_end))
                            };
                            let name = cue.original.label.as_deref()
                                .map(str::to_owned)
                                .unwrap_or_else(|| format!("Cue {}", cue.original.id));
                            ui.label(format!("{position} · {name}"));
                        }
                    });
            }
            let browse = |app: &mut Self, cursor: Option<String>, ctx: &egui::Context| {
                app.query_with_project(
                    "sequences.inspect",
                    json!({"sequence_id":sequence,"revision":group.key.revision,"projection":"marker_page","limit":32,"cursor":cursor}),
                    Some(ProjectRef { id: group.key.project.clone(), expected_revision: None }),
                    app.project_action(Phase::Markers),
                    ctx,
                );
            };
            if ui.add_enabled(idle, egui::Button::new("Load markers")).clicked() {
                browse(self, None, ui.ctx());
            }
            let mut remove = None;
            let mut chosen = None;
            let mut next = None;
            if let Some(page) = &self.projects.marker_page {
                if page.items.is_empty() {
                    ui.label("No markers on this page");
                }
                for marker in &page.items {
                    ui.horizontal(|ui| {
                        ui.label(format!("{} · {}", exact(marker.at), marker.name));
                        if ui.add_enabled(idle, egui::Button::new("Edit")).clicked() {
                            chosen = Some(marker.clone());
                        }
                        if ui.add_enabled(idle, egui::Button::new("Remove")).clicked() {
                            remove = Some(marker.id.clone());
                        }
                    });
                }
                if let Some(cursor) = &page.next
                    && ui.add_enabled(idle, egui::Button::new("Next markers")).clicked()
                {
                    next = Some(cursor.clone());
                }
            }
            if let Some(marker) = remove {
                self.mutate_project("markers.remove", json!({"sequence_id":sequence,"marker_id":marker}), ui.ctx());
            }
            if let Some(marker) = chosen {
                self.projects.marker_edit = Some(marker.id);
                self.projects.forms.marker_name = marker.name;
                self.projects.forms.marker_comment = marker.comment.unwrap_or_default();
                self.projects.forms.marker_at = ExactForm::from_time(marker.at);
                self.projects.forms.marker_length = ExactForm::from_time(marker.length);
                self.projects.forms.marker_color = match marker.color {
                    nw_domain::projects::MarkerColor::Blue => "blue",
                    nw_domain::projects::MarkerColor::Green => "green",
                    nw_domain::projects::MarkerColor::Orange => "orange",
                    nw_domain::projects::MarkerColor::Red => "red",
                    nw_domain::projects::MarkerColor::Violet => "violet",
                }.into();
            }
            if next.is_some() {
                browse(self, next, ui.ctx());
            }
            ui.add_enabled_ui(idle, |ui| {
                ui.label("Marker name");
                ui.add(egui::TextEdit::singleline(&mut self.projects.forms.marker_name).char_limit(128));
                rational(ui, "Position (seconds)", &mut self.projects.forms.marker_at);
                rational(ui, "Length (seconds)", &mut self.projects.forms.marker_length);
                let color = &mut self.projects.forms.marker_color;
                egui::ComboBox::from_label("Marker color").selected_text(color.as_str()).show_ui(ui, |ui| {
                    for name in ["blue", "green", "orange", "red", "violet"] {
                        ui.selectable_value(color, name.to_owned(), name);
                    }
                });
                let editing = self.projects.marker_edit.is_some();
                if editing {
                    ui.label("Marker comment");
                    ui.add(
                        egui::TextEdit::multiline(&mut self.projects.forms.marker_comment)
                            .char_limit(nw_domain::projects::MAX_MARKER_COMMENT_BYTES)
                            .desired_rows(2),
                    );
                    if ui.button("Cancel edit").clicked() {
                        self.projects.clear_marker_edit();
                        return;
                    }
                }
                let submit = if editing { "Save marker" } else { "Add marker" };
                if ui.button(submit).clicked() {
                    let input = (self.projects.forms.marker_at.value(), self.projects.forms.marker_length.value());
                    match input {
                        (Ok(at), Ok(length)) => {
                            let mut params = json!({"sequence_id":sequence,"name":self.projects.forms.marker_name,
                                "at":at,"length":length,"color":self.projects.forms.marker_color});
                            let command = if let Some(marker_id) = &self.projects.marker_edit {
                                params["marker_id"] = json!(marker_id);
                                params["comment"] = json!(self.projects.forms.marker_comment);
                                nw_domain::projects::MARKER_UPDATE
                            } else {
                                "markers.place"
                            };
                            self.mutate_project(command, params, ui.ctx());
                        }
                        (Err(error), _) | (_, Err(error)) => self.error = Some(error),
                    }
                }
            });
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn native_picture(&mut self, ui: &mut egui::Ui, group: &Group, sequence: &str, idle: bool) {
        let raw = self.client.supports_native_picture();
        let retained = self.client.supports_retained_program();
        if !raw && !retained {
            return;
        }
        let current_time = self.projects.forms.preview_at.value().ok();
        if self.projects.native_picture.as_ref().is_some_and(|view| {
            view.requested_time.is_some() && view.requested_time != current_time
        }) {
            self.projects.native_picture = None;
        }
        let playing = self
            .projects
            .native_picture
            .as_ref()
            .is_some_and(|view| view.active);
        ui.add_enabled(
            idle && !playing,
            egui::Checkbox::new(&mut self.projects.forms.native_preview_sound, "Sound"),
        );
        let short = ui
            .add_enabled(
                idle && !playing && raw,
                egui::Button::new("Play timeline window"),
            )
            .clicked();
        let visible = ui
            .add_enabled(idle && !playing, egui::Button::new("Play visible range"))
            .clicked();
        if playing && ui.button("Stop playback").clicked() {
            self.projects.native_picture = None;
        } else if visible && retained {
            let Some(settings) = group.sequence.as_ref().map(|sequence| &sequence.settings) else {
                return;
            };
            let audio = self.projects.forms.native_preview_sound;
            let frame_rate = settings.frame_rate;
            if let Err(error) = nw_domain::preview::program_delivery::validate_native_monitor_timing(
                group.view.range,
                frame_rate,
            ) {
                self.error = Some(error.message);
                return;
            }
            let project = ProjectRef {
                id: group.key.project.clone(),
                expected_revision: None,
            };
            let params = json!({"sequence_id":sequence,"revision":group.key.revision,"range":group.view.range});
            let Some(capture) = self.new_request(
                nw_domain::preview::PROGRAM_PLAYBACK_COMMAND,
                params,
                Some(project),
            ) else {
                return;
            };
            let mailbox = crate::NativePictureMailbox::default();
            mailbox.set_display_deadline(std::time::Instant::now());
            self.client.play_retained_program(
                capture,
                frame_rate,
                audio,
                mailbox.clone(),
                ui.ctx().clone(),
            );
            self.projects.preview_frame = None;
            self.projects.native_picture = Some(NativePictureView {
                mailbox,
                requested_time: None,
                picture: None,
                active: true,
            });
        } else if short || visible {
            use nw_domain::{
                preview::{native_wire::OpenRequest, program_window},
                projects::{EntityId, ProjectId, Revision},
            };
            let prepare = || -> Result<(OpenRequest, Rational), String> {
                let settings = &group.sequence.as_ref().ok_or("Select a sequence")?.settings;
                let start = self.projects.forms.preview_at.value()?;
                let audio = self.projects.forms.native_preview_sound;
                let sample_rate = settings.sample_rate;
                if sample_rate == 0 {
                    return Err("The selected sequence has no sample clock".into());
                }
                let common_sample_grid = if audio {
                    let ratio = Rational::new(i64::from(sample_rate), 48_000)
                        .map_err(|error| error.message)?;
                    sample_rate / ratio.numerator() as u32
                } else {
                    sample_rate
                };
                let range = if visible {
                    group.view.range
                } else {
                    program_window(start, settings.frame_rate, common_sample_grid)
                        .map_err(|error| error.message)?
                };
                Ok((
                    OpenRequest {
                        project_id: ProjectId::parse(group.key.project.clone())
                            .map_err(|error| error.message)?,
                        sequence_id: EntityId::parse(sequence).map_err(|error| error.message)?,
                        revision: Revision::parse(&group.key.revision)
                            .map_err(|error| error.message)?,
                        range,
                        width: 320,
                        height: 180,
                        audio,
                    },
                    start,
                ))
            };
            match prepare() {
                Ok((request, requested_time)) => {
                    let mailbox = crate::NativePictureMailbox::default();
                    self.client
                        .play_native_picture(request, mailbox.clone(), ui.ctx().clone());
                    self.projects.preview_frame = None;
                    self.projects.native_picture = Some(NativePictureView {
                        mailbox,
                        requested_time: Some(requested_time),
                        picture: None,
                        active: true,
                    });
                }
                Err(problem) => self.error = Some(problem),
            }
        }
        if let Some(view) = self.projects.native_picture.as_mut() {
            if !view.mailbox.display_allowed() {
                view.picture = None;
            }
            let (frame, outcome) = view.mailbox.take();
            if let Some(frame) = frame {
                let rgba = egui::ColorImage::from_rgba_unmultiplied(
                    [frame.width, frame.height],
                    &frame.rgba,
                );
                if let Some((at, image)) = view.picture.as_mut() {
                    *at = frame.at;
                    image.set(rgba, egui::TextureOptions::LINEAR);
                } else {
                    let texture =
                        ui.ctx()
                            .load_texture("native-program", rgba, egui::TextureOptions::LINEAR);
                    view.picture = Some((frame.at, texture));
                }
            }
            if let Some(result) = outcome {
                view.active = false;
                if let Err(error) = result {
                    self.error = Some(error);
                }
            }
            if let Some((at, texture)) = &view.picture {
                ui.small(format!("Sequence time {} s", exact(*at)));
                let width = ui.available_width().clamp(1.0, 640.0);
                ui.image((texture.id(), egui::vec2(width, width * 180.0 / 320.0)));
            } else if view.active {
                ui.small("Preparing picture...");
            }
        }
    }

    fn timeline_preview(&mut self, ui: &mut egui::Ui, group: &Group) {
        let Some(sequence) = &group.view.sequence else {
            return;
        };
        ui.collapsing("Timeline frame", |ui| {
            let idle = self.request_idle() && !self.projects.stale && !self.projects.source_form;
            ui.add_enabled_ui(idle, |ui| {
                let at = &mut self.projects.forms.preview_at;
                rational(ui, "Sequence time (seconds)", at);
                let mut request = None;
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Decode timeline frame").clicked() {
                        request = Some(at.value());
                    }
                    if let Some(sequence) = &group.sequence {
                        for (frames, label) in [(-1, "Previous frame"), (1, "Next frame")] {
                            let adjacent = at.stepped_frame(sequence.settings.frame_rate, frames);
                            if ui
                                .add_enabled(adjacent.is_ok(), egui::Button::new(label))
                                .clicked()
                            {
                                request = Some(adjacent);
                            }
                        }
                    }
                });
                match request {
                    Some(Ok(time)) => {
                        #[cfg(not(target_arch = "wasm32"))]
                        {
                            self.projects.native_picture = None;
                        }
                        *at = ExactForm::new(
                            &time.numerator().to_string(),
                            &time.denominator().to_string(),
                        );
                        self.projects.preview_frame = None;
                        self.query_with_project(
                            "timeline.preview_frame",
                            json!({"sequence_id":sequence,"revision":group.key.revision,"at":time}),
                            Some(ProjectRef {
                                id: group.key.project.clone(),
                                expected_revision: None,
                            }),
                            self.project_action(Phase::PreviewFrame),
                            ui.ctx(),
                        );
                    }
                    Some(Err(error)) => self.error = Some(error),
                    None => {}
                }
            });
            #[cfg(not(target_arch = "wasm32"))]
            self.native_picture(ui, group, sequence, idle);
            #[cfg(target_arch = "wasm32")]
            if let Some(settings) = group.sequence.as_ref().map(|sequence| &sequence.settings)
                && crate::web::source_segment::supported()
                && ui.add_enabled(idle, egui::Button::new("Prepare timeline playback")).clicked()
            {
                let window = self.projects.forms.preview_at.value().and_then(|start| {
                    nw_domain::preview::program_window(start, settings.frame_rate, settings.sample_rate)
                        .map_err(|error| error.message)
                });
                match window {
                    Ok(range) => {
                        self.client.close_browser_playback();
                        self.query_with_project(
                            nw_domain::preview::PROGRAM_SEGMENT_COMMAND,
                            json!({"sequence_id":sequence,"revision":group.key.revision,"range":range}),
                            Some(ProjectRef { id: group.key.project.clone(), expected_revision: None }),
                            self.project_action(Phase::ProgramSegment),
                            ui.ctx(),
                        );
                    }
                    Err(error) => self.error = Some(error),
                }
            }
            #[cfg(target_arch = "wasm32")]
            if crate::web::source_segment::supported()
                && ui.add_enabled(idle && group.sequence.is_some(), egui::Button::new("Play visible range")).clicked()
            {
                let input = nw_domain::commands::parse::<nw_domain::preview::ProgramPlaybackRequest>(json!({
                    "project_id":group.key.project,
                    "selection":{"sequence_id":sequence,"revision":group.key.revision,"range":group.view.range},
                }));
                match input {
                    Ok(input) => self.client.open_browser_program(input),
                    Err(error) => self.error = Some(error.message),
                }
            }
            self.program_save_panel(ui, group, idle);
            if let Some((at, texture)) = &self.projects.preview_frame
                && self.projects.forms.preview_at.value().ok() == Some(*at)
            {
                let width = ui
                    .available_width()
                    .clamp(1.0, (nw_domain::preview::WIDTH * 2) as f32);
                let height =
                    width * nw_domain::preview::HEIGHT as f32 / nw_domain::preview::WIDTH as f32;
                ui.image((texture.id(), egui::vec2(width, height)));
            }
            self.timeline_scope_controls(ui, group, idle);
            self.project_frame_export_panel(ui, group, idle);
        });
        if let (Some(track), Some(settings)) = (&group.view.track, &group.track)
            && settings.kind == TrackKind::Video
        {
            ui.collapsing("Export picture track as EDL", |ui| {
                let ready = self.project_ready();
                if ui.add_enabled(ready, egui::Button::new("Prepare cut list")).clicked() {
                    self.projects.edl = None;
                    self.query_with_project(
                        "interchange.edl.export",
                        json!({"sequence_id":sequence,"track_id":track,"revision":group.key.revision,"range":group.view.range}),
                        Some(ProjectRef { id: group.key.project.clone(), expected_revision: None }),
                        self.project_action(Phase::EdlExport),
                        ui.ctx(),
                    );
                }
                if let Some(edl) = &self.projects.edl {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Copy EDL").clicked() {
                            ui.ctx().copy_text(edl.document.clone());
                        }
                        if ui.button("Copy reel map").clicked() {
                            match serde_json::to_string_pretty(&edl.reels) {
                                Ok(text) => ui.ctx().copy_text(text),
                                Err(error) => self.error = Some(error.to_string()),
                            }
                        }
                    });
                }
            });
            if let Some(sequence_settings) =
                group.sequence.as_ref().map(|sequence| &sequence.settings)
            {
                let rate = sequence_settings.frame_rate;
                let fps = rate.numerator();
                if rate.denominator() == 1 && matches!(fps, 24 | 25 | 30) {
                    ui.collapsing("Import picture cut list", |ui| {
                        let ready = self.project_ready();
                        let forms = &mut self.projects.forms;
                        let limit = nw_domain::interchange::MAX_DOCUMENT_BYTES;
                        ui.add(egui::TextEdit::multiline(&mut forms.edl_document)
                            .hint_text("CMX 3600 cut list").desired_rows(5).char_limit(limit));
                        ui.add(egui::TextEdit::multiline(&mut forms.edl_reels)
                            .hint_text("JSON reel map, if the list contains media reels").desired_rows(3).char_limit(limit));
                        let can_apply = ready && !forms.edl_document.trim().is_empty();
                        if ui.add_enabled(can_apply, egui::Button::new("Apply cut list")).clicked() {
                            if forms.edl_document.len().max(forms.edl_reels.len()) > limit {
                                self.error = Some("EDL input exceeds 16 KiB".into());
                                return;
                            }
                            let reels = if forms.edl_reels.trim().is_empty() {
                                Ok(json!([]))
                            } else {
                                nw_domain::commands::decode_json(forms.edl_reels.as_bytes())
                            };
                            match reels {
                                Ok(reels) => {
                                    let parameters = json!({"sequence_id":sequence,"track_id":track,
                                        "frames_per_second":fps,"document":forms.edl_document,"reels":reels});
                                    self.mutate_project("interchange.edl.import", parameters, ui.ctx());
                                }
                                Err(error) => self.error = Some(error.message),
                            }
                        }
                    });
                }
            }
        }
        if let Some(track) = &group.view.track {
            for format in [
                TrackExchange::Otio,
                TrackExchange::Fcp7,
                TrackExchange::Fcpxml,
                TrackExchange::Aaf,
                TrackExchange::Omf,
            ] {
                let (heading, copy, hint, export_command, import_command) = match format {
                    TrackExchange::Otio => (
                        "OpenTimelineIO",
                        "Copy OTIO",
                        "OpenTimelineIO JSON",
                        "interchange.otio.export",
                        "interchange.otio.import",
                    ),
                    TrackExchange::Fcp7 => (
                        "Final Cut Pro 7 XML",
                        "Copy XML",
                        "Final Cut Pro 7 XML",
                        "interchange.fcp7.export",
                        "interchange.fcp7.import",
                    ),
                    TrackExchange::Fcpxml => (
                        "Final Cut Pro XML",
                        "Copy FCPXML",
                        "Final Cut Pro XML",
                        "interchange.fcpxml.export",
                        "interchange.fcpxml.import",
                    ),
                    TrackExchange::Aaf => (
                        "AAF",
                        "Copy Base64 document",
                        "Linked AAF document in Base64",
                        "interchange.aaf.export",
                        "interchange.aaf.import",
                    ),
                    TrackExchange::Omf => (
                        "OMF 2",
                        "Copy Base64 document",
                        "Linked OMF 2 document in Base64",
                        "interchange.omf.export",
                        "interchange.omf.import",
                    ),
                };
                ui.collapsing(heading, |ui| {
                    let ready = self.project_ready();
                    if ui.add_enabled(ready, egui::Button::new("Prepare track export")).clicked() {
                        self.projects.track_documents.remove(&format);
                        self.query_with_project(
                            export_command,
                            json!({"sequence_id":sequence,"track_id":track,"revision":group.key.revision,"range":group.view.range}),
                            Some(ProjectRef { id: group.key.project.clone(), expected_revision: None }),
                            self.project_action(Phase::TrackExport(format)),
                            ui.ctx(),
                        );
                    }
                    if let Some(document) = self.projects.track_documents.get(&format) {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button(copy).clicked() {
                                ui.ctx().copy_text(document.document.clone());
                            }
                            if ui.button("Copy media bindings").clicked() {
                                match serde_json::to_string_pretty(&document.sources) {
                                    Ok(text) => ui.ctx().copy_text(text),
                                    Err(error) => self.error = Some(error.to_string()),
                                }
                            }
                        });
                    }
                    use nw_domain::interchange::{MAX_BINARY_IMPORT_BASE64_BYTES, MAX_OTIO_BYTES};
                    let (document, bindings) = self.projects.forms.track_imports.entry(format).or_default();
                    let document_limit = if format.is_binary() { MAX_BINARY_IMPORT_BASE64_BYTES } else { MAX_OTIO_BYTES };
                    ui.add(egui::TextEdit::multiline(document)
                        .hint_text(hint).desired_rows(5).char_limit(document_limit));
                    ui.add(egui::TextEdit::multiline(bindings)
                        .hint_text("JSON media bindings for external clips").desired_rows(3).char_limit(MAX_OTIO_BYTES));
                    let can_apply = ready && !document.trim().is_empty();
                    if ui.add_enabled(can_apply, egui::Button::new("Import at range start")).clicked() {
                        if document.len() > document_limit || bindings.len() > MAX_OTIO_BYTES {
                            self.error = Some(format!("{heading} document or media bindings exceed the size limit"));
                            return;
                        }
                        let sources = if bindings.trim().is_empty() {
                            Ok(json!([]))
                        } else {
                            nw_domain::commands::decode_json(bindings.as_bytes())
                        };
                        match sources {
                            Ok(sources) => {
                                let field = if format.is_binary() { "document_base64" } else { "document" };
                                let mut input = json!({"sequence_id":sequence,"track_id":track,
                                    "start":group.view.range.start,"sources":sources});
                                input[field] = json!(document.as_str());
                                self.mutate_project(import_command, input, ui.ctx());
                            }
                            Err(error) => self.error = Some(error.message),
                        }
                    }
                });
            }
        }
        self.timeline_export_controls(ui, group);
    }

    fn project_link_controls(&mut self, ui: &mut egui::Ui, group: &Group) {
        ui.separator();
        let count = self
            .projects
            .clip_selection
            .as_ref()
            .filter(|selection| selection.matches(group))
            .map_or(0, |selection| selection.seeds.len());
        ui.label(format!("Group selection: {count} / 128 clips"));
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    self.project_ready() && count != 0,
                    egui::Button::new("Clear selection"),
                )
                .clicked()
            {
                self.projects.clip_selection = None;
            }
            if ui
                .add_enabled(
                    self.project_link_params(false).is_some(),
                    egui::Button::new("Link"),
                )
                .clicked()
            {
                self.project_link_selection(false, ui.ctx());
            }
            if ui
                .add_enabled(
                    self.project_link_params(true).is_some(),
                    egui::Button::new("Unlink"),
                )
                .clicked()
            {
                self.project_link_selection(true, ui.ctx());
            }
        });
        ui.small("Select clips beside their rows. Link needs two selections. Unlink uses selections or the inspected linked clip. Existing linked companions are included, even on other pages or tracks.");
        if let Some(clip) = &group.clip {
            if let Some(id) = &clip.link_group_id {
                ui.small(format!("Inspected group: {id}"));
            } else {
                ui.small("Inspected clip has no group recorded.");
            }
        }
    }
    fn project_sequence_window(&mut self, ctx: &egui::Context) {
        if !self.projects.sequence_form {
            return;
        }
        let mut open = true;
        egui::Window::new("New sequence")
            .order(egui::Order::Foreground)
            .collapsible(false)
            .default_pos(egui::pos2(280.0, 100.0))
            .default_width(560.0)
            .open(&mut open)
            .show(ctx, |ui| {
                let ready = self.project_ready();
                egui::ScrollArea::vertical()
                    .max_height(520.0)
                    .show(ui, |ui| {
                        ui.add_enabled_ui(ready, |ui| {
                            ui.label("Sequence name");
                            let name = ui.add(
                                egui::TextEdit::singleline(&mut self.projects.forms.sequence_name)
                                    .id(egui::Id::unique("project-sequence-name"))
                                    .char_limit(128)
                                    .desired_width(f32::INFINITY),
                            );
                            if self.projects.focus_sequence {
                                name.request_focus();
                                self.projects.focus_sequence = false;
                            }
                            ui.horizontal(|ui| {
                                number(ui, "Width", &mut self.projects.forms.width, 90.0);
                                number(ui, "Height", &mut self.projects.forms.height, 90.0);
                            });
                            rational(ui, "Frame rate", &mut self.projects.forms.frame_rate);
                            ui.horizontal(|ui| {
                                number(
                                    ui,
                                    "Sample rate",
                                    &mut self.projects.forms.sample_rate,
                                    100.0,
                                );
                                egui::ComboBox::from_id_salt("project-audio-layout")
                                    .selected_text(&self.projects.forms.audio_layout)
                                    .show_ui(ui, |ui| {
                                        for layout in
                                            ["mono", "stereo", "2.1", "3.0", "4.0", "5.1", "7.1"]
                                        {
                                            ui.selectable_value(
                                                &mut self.projects.forms.audio_layout,
                                                layout.into(),
                                                layout,
                                            );
                                        }
                                    });
                            });
                            ui.label("Video track names — one per line");
                            ui.add(
                                egui::TextEdit::multiline(&mut self.projects.forms.video_tracks)
                                    .desired_rows(3)
                                    .char_limit(8192)
                                    .desired_width(f32::INFINITY),
                            );
                            ui.label("Audio track names — one per line");
                            ui.add(
                                egui::TextEdit::multiline(&mut self.projects.forms.audio_tracks)
                                    .desired_rows(2)
                                    .char_limit(8192)
                                    .desired_width(f32::INFINITY),
                            );
                            if ui.button("Create sequence").clicked() {
                                match self.projects.forms.sequence() {
                                    Ok(params) => {
                                        self.mutate_project("sequences.create", params, ui.ctx())
                                    }
                                    Err(error) => self.error = Some(error),
                                }
                            }
                        });
                        self.project_status(ui);
                    });
            });
        self.projects.sequence_form = open;
    }
    fn project_source_window(&mut self, ctx: &egui::Context) {
        if !self.projects.source_form {
            return;
        }
        let mut open = true;
        let mut close_for_placement = false;
        egui::Window::new("Place source").order(egui::Order::Foreground).collapsible(false).default_pos(egui::pos2(270.0,90.0)).default_width(650.0).open(&mut open).show(ctx,|ui| {
            let idle=self.request_idle();
            egui::ScrollArea::vertical().id_salt("project-place-source").max_height(560.0).show(ui,|ui| {
                ui.add_enabled_ui(idle,|ui| {
                    let focus_solid = ui.horizontal(|ui| {
                        let clicked = ui.selectable_value(&mut self.projects.forms.registered,false,"Finite solid").clicked();
                        ui.selectable_value(&mut self.projects.forms.registered,true,"Registered media");
                        clicked
                    }).inner;
                    if focus_solid {
                        self.stop_project_playback();
                    }
                    if self.projects.forms.registered {
                        ui.label("Use a source already registered in Cleanup under this session.");
                        if ui.button("Refresh registered sources").clicked() {
                            self.query("assets.list",json!({"limit":PAGE,"replace_snapshot":self.projects.assets_snapshot}),self.project_action(Phase::Assets),ui.ctx());
                        }
                        let mut selected=None;
                        for asset in &self.projects.assets {
                            if ui.button(format!("Inspect source {}",asset.display_name)).clicked() { selected=Some(asset.id.clone()); }
                        }
                        if let Some(id)=selected { self.query("assets.inspect",json!({"id":id}),self.project_action(Phase::Asset),ui.ctx()); }
                        if self.projects.assets_cursor.is_some() && ui.button("Next sources page").clicked() {
                            self.query("assets.list",json!({"limit":PAGE,"cursor":self.projects.assets_cursor}),self.project_action(Phase::Assets),ui.ctx());
                        }
                        if let Some(asset)=self.projects.asset.clone() {
                            ui.label(format!("Source: {}",asset.display_name)); ui.small(&asset.id);
                            ui.label("Physical source stream");
                            for stream in &asset.probe.streams {
                                if matches!(stream.kind,nw_domain::mux::StreamKind::Video|nw_domain::mux::StreamKind::Audio) && !stream.attached_picture() {
                                    ui.selectable_value(&mut self.projects.stream,Some(stream.index),format!("#{} · {:?} · {}",stream.index,stream.kind,stream.codec));
                                }
                            }
                        }
                    } else {
                        ui.label("RGBA — four finite channels between zero and one");
                        let rgba = ui.add(egui::TextEdit::singleline(&mut self.projects.forms.rgba).char_limit(128).desired_width(320.0));
                        if focus_solid { rgba.request_focus(); }
                        rational(ui,"Finite source duration (seconds)",&mut self.projects.forms.duration);
                    }
                    rational(ui,"Source start (seconds)",&mut self.projects.forms.source_start);
                    rational(ui,"Source end (seconds)",&mut self.projects.forms.source_end);
                    rational(ui,"Place at (sequence seconds)",&mut self.projects.forms.sequence_start);
                });
                let ready=self.project_ready() && self.projects.group.as_ref().is_some_and(|group| group.track.is_some());
                if ui.add_enabled(ready,egui::Button::new("Place on selected track")).clicked() {
                    let params=self.projects.forms.place(self.projects.group.as_ref().expect("Ready group"),self.projects.asset.as_deref(),self.projects.stream);
                    match params { Ok(params)=>self.mutate_project("clips.place",params,ui.ctx()), Err(error)=>self.error=Some(error) }
                }
                if self.projects.group.as_ref().is_some_and(|group| group.view.show_lanes)
                    && ui.add_enabled(ready, egui::Button::new("Use source in track lanes")).clicked()
                {
                    match self.arm_project_source() {
                        Ok(()) => close_for_placement = true,
                        Err(error) => self.error = Some(error),
                    }
                }
                self.project_status(ui);
                if self.projects.forms.registered && let Some(asset) = self.projects.asset.clone() {
                    ui.add_enabled(idle, egui::Checkbox::new(&mut self.projects.forms.asset_relative, "Source times relative to asset start"));
                    ui.push_id("project-source-monitor", |ui| self.preview_source_panel(ui, &asset));
                    self.project_source_mark_controls(ui, &asset);
                    close_for_placement |= self.source_patch_controls(ui, &asset);
                    self.project_source_keys(&asset, ui.ctx());
                }
                self.project_import_place_controls(ui);
            });
        });
        open &= !close_for_placement;
        if !open {
            self.stop_project_playback();
        }
        self.projects.source_form = open;
    }
}
