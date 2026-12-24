//! Native and browser share these controls; projections, never optimistic edits, draw the view.
mod catalog;
mod edit;
pub(super) mod effects;
mod markers;
mod program_preview;
#[cfg(test)]
mod program_preview_coverage_tests;
mod timeline_input;
mod transitions;
#[cfg(test)]
mod ui_tail_coverage_tests;
use super::forms::ExactForm;
use super::*;

fn number(ui: &mut egui::Ui, label: &str, value: &mut String, width: f32) {
    let edit = egui::TextEdit::singleline(value)
        .char_limit(20)
        .desired_width(width);
    let response = if label.is_empty() {
        ui.add(edit)
    } else {
        let lbl = ui.label(label);
        ui.add(edit).labelled_by(lbl.id)
    };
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

    fn project_status(&mut self, ui: &mut egui::Ui) {
        let t = self.current_tokens();
        ui.label(
            egui::RichText::new(if self.waiting {
                "Working with the project owner…"
            } else {
                &self.status
            })
            .color(t.text),
        );
        if let Some(accepted) = &self.projects.acceptance {
            ui.small(accepted);
        }
        if self.projects.stale && self.projects.group.is_some() {
            crate::theme::status_pill(
                ui,
                t,
                "Stale captured view — Refresh before another edit.",
                crate::theme::Tone::Warning,
            );
        }
        if let Some(error) = &self.error {
            ui.add(
                egui::Label::new(egui::RichText::new(error).color(t.danger))
                    .wrap_mode(egui::TextWrapMode::Wrap),
            );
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
                if ui
                    .add_enabled(
                        self.project_add_edit_input().is_some(),
                        egui::Button::new("Add Edit"),
                    )
                    .on_hover_text("Split selected clips at the playhead, or use the focused track")
                    .clicked()
                {
                    self.project_add_edit(ui.ctx());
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
                self.gap_navigation_controls(ui, &group);
                self.subsequence_controls(ui, &group);
                self.match_frame_control(ui);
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
                    let mut label = format!(
                        "Clip {} · [{}, {})",
                        short(clip.id.as_str()),
                        exact(clip.sequence_start),
                        exact(clip_end)
                    );
                    if let Some(color_label) = clip.label_id {
                        label.push_str(" · ");
                        label.push_str(color_label.name());
                    }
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
                    let t = self.current_tokens();
                    let (response, painter) = ui.allocate_painter(
                        egui::vec2(ui.available_width(), 34.0),
                        egui::Sense::hover(),
                    );
                    let cp = painter.with_clip_rect(response.rect);
                    cp.rect(
                        response.rect,
                        egui::CornerRadius::same(4),
                        t.field_bg,
                        egui::Stroke::new(1.0, t.border_subtle),
                        egui::StrokeKind::Inside,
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
                    cp.rect_filled(
                        rect,
                        egui::CornerRadius::same(3),
                        if let Some(label_id) = clip.label_id {
                            asset_labels::clip_color(label_id)
                        } else if active {
                            t.accent
                        } else {
                            t.elevated_bg
                        },
                    );
                    if active {
                        cp.rect_stroke(
                            rect,
                            egui::CornerRadius::same(3),
                            egui::Stroke::new(1.0, t.focus),
                            egui::StrokeKind::Inside,
                        );
                    }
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
                            ui.checkbox(
                                &mut self.projects.forms.straight_alpha,
                                "Straight-alpha solids (RGB8)",
                            )
                            .on_hover_text(
                                "Composite one translucent solid over an opaque solid or black.",
                            );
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
