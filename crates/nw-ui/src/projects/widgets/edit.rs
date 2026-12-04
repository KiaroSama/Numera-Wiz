//! Controls for inspecting and editing captured timeline clips.
use super::*;

impl WizApp {
    pub(super) fn project_details(&mut self, ui: &mut egui::Ui) {
        let Some(group) = self.projects.group.clone() else {
            return;
        };
        let ready = self.project_ready();
        ui.heading("Selected detail");
        ui.label(format!("Project revision {}", group.key.revision));
        ui.small(format!(
            "Schema: {}",
            group.summary["compatibility"].as_str().unwrap_or("unknown")
        ));
        ui.small(format!(
            "Writer: {}",
            group.summary["writer_status"].as_str().unwrap_or("unknown")
        ));
        ui.small("Each command is checked against your current access profile.");
        ui.separator();
        let selected = self.has_project_clip_selection(&group);
        if let Some(clip) = &group.clip {
            ui.monospace(group.view.clip.as_deref().unwrap_or(""));
            if !group
                .viewport
                .items
                .iter()
                .any(|row| Some(row.id.as_str()) == group.view.clip.as_deref())
            {
                ui.small("The inspected clip is outside the current viewport page.");
            }
            ui.label(format!("Sequence start: {} s", exact(clip.sequence_start)));
            ui.label(format!("Duration: {} s", exact(clip.duration)));
            ui.label(format!(
                "Source range: [{}, {}) s",
                exact(clip.source_range.start),
                exact(clip.source_range.end)
            ));
            if let Some(source) = &group.source {
                ui.label(format!(
                    "Source: {}",
                    source["source_kind"].as_str().unwrap_or("opaque")
                ));
                ui.small(source["id"].as_str().unwrap_or(""));
                if let Some(label) = source["label_id"]
                    .as_str()
                    .and_then(|id| nw_domain::projects::asset_labels::LabelId::parse(id).ok())
                {
                    ui.label(format!("Project source label: {}", label.name()));
                }
                if let Some(asset) = source["asset_id"].as_str() {
                    ui.label(format!("Original registered asset: {asset}"));
                    ui.label(format!("Physical stream: {}", source["stream_index"]));
                    if let Some(axis) = match source["source_clock"]["axis"].as_str() {
                        Some("original_pts") => Some("original presentation time"),
                        Some("asset_relative") => Some("asset-relative time"),
                        _ => None,
                    } {
                        ui.small(format!("Range clock: {axis}"));
                    }
                }
            }
            ui.separator();
        } else {
            ui.label("Select a visible clip to inspect exact time and source details.");
            if !selected {
                self.project_link_controls(ui, &group);
                self.timeline_preview(ui, &group);
                self.timeline_clipboard_controls(ui, &group);
                self.project_through_edit_controls(ui, &group);
                self.sequence_marker_navigation_without_clip(ui, &group);
                return;
            }
        }
        let ready_on_track = ready
            && group.track.as_ref().is_some_and(|track| !track.locked)
            && group
                .sequence
                .as_ref()
                .is_some_and(|sequence| !sequence.locked);
        let edit_ready = ready_on_track && group.clip.as_ref().is_some_and(|clip| !clip.locked);
        let selection_ready = if selected { ready } else { edit_ready };
        ui.add_enabled_ui(selection_ready,|ui| {
            rational(ui,"Move by (seconds)",&mut self.projects.forms.delta);
            if ui.button(if selected { "Move selected clips" } else { "Move selected clip" }).clicked() {
                match self.projects.forms.delta.value() {
                    Ok(delta)=>self.project_edit_clips(ClipEdit::Move(delta),ui.ctx()),
                    Err(error)=>self.error=Some(error),
                }
            }
            if group.clip.is_some() {
                let mut split = |ui: &mut egui::Ui| {
                    rational(ui,"Split at (sequence seconds)",&mut self.projects.forms.split);
                    if ui.button("Split selected clip").clicked() {
                        match self.projects.forms.split.value() {
                            Ok(at)=>self.mutate_project("clips.split",json!({"clip_id":group.view.clip,"at_sequence":at,"link_policy":"expand"}),ui.ctx()),
                            Err(error)=>self.error=Some(error),
                        }
                    }
                };
                if selected {
                    ui.add_enabled_ui(edit_ready, split);
                } else {
                    split(ui);
                }
            }
            if ui.button(if selected { "Lift selected clips" } else { "Lift selected clip" }).clicked() {
                self.project_edit_clips(ClipEdit::Lift,ui.ctx());
            }
        });
        self.project_link_controls(ui, &group);
        if selected {
            ui.horizontal_wrapped(|ui| {
                for (locked, label) in [
                    (true, "Lock selected clips"),
                    (false, "Unlock selected clips"),
                ] {
                    if ui.add_enabled(ready, egui::Button::new(label)).clicked() {
                        self.project_edit_clips(ClipEdit::SetLocked(locked), ui.ctx());
                    }
                }
            });
        } else if let Some(clip) = &group.clip {
            let label = if clip.locked {
                "Unlock clip"
            } else {
                "Lock clip"
            };
            if ui
                .add_enabled(ready_on_track, egui::Button::new(label))
                .clicked()
            {
                self.project_edit_clips(ClipEdit::SetLocked(!clip.locked), ui.ctx());
            }
        }
        self.timeline_preview(ui, &group);
        if group.clip.is_some() {
            self.timeline_markers(ui, &group);
        }
        ui.add_enabled_ui(selection_ready, |ui| {
            ui.collapsing(
                if selected {
                    "Trim selected clips"
                } else {
                    "Trim linked clips"
                },
                |ui| {
                    rational(
                        ui,
                        "Trim from beginning (seconds)",
                        &mut self.projects.forms.trim_head,
                    );
                    rational(
                        ui,
                        "Trim from end (seconds)",
                        &mut self.projects.forms.trim_tail,
                    );
                    if ui.button("Apply trim").clicked() {
                        match (
                            self.projects.forms.trim_head.value(),
                            self.projects.forms.trim_tail.value(),
                        ) {
                            (Ok(head), Ok(tail)) => {
                                self.project_edit_clips(ClipEdit::Trim { head, tail }, ui.ctx())
                            }
                            (Err(error), _) | (_, Err(error)) => self.error = Some(error),
                        }
                    }
                },
            );
        });
        if group.clip.is_none() {
            self.project_selected_clip_labels(ui, &group);
            self.project_through_edit_controls(ui, &group);
            self.sequence_marker_navigation_without_clip(ui, &group);
            self.project_clip_gain(ui, &group, selected);
            self.project_clip_participation(ui, &group, selection_ready);
            return;
        }
        ui.add_enabled_ui(edit_ready, |ui| {
            ui.collapsing("Slip linked clips", |ui| {
                rational(ui, "Source offset (seconds)", &mut self.projects.forms.slip_delta);
                if ui.button("Apply slip").clicked() {
                    match self.projects.forms.slip_delta.value() {
                        Ok(delta) => self.mutate_project("clips.slip", json!({
                            "clip_ids":[group.view.clip],"delta":delta,"link_policy":"expand"
                        }), ui.ctx()),
                        Err(error) => self.error = Some(error),
                    }
                }
            });
            if let (Some(left_id), Some(left)) = (&group.view.clip, &group.clip)
                && !left.locked
                && let Ok(boundary) = left.end()
                && let Some(right) = group.viewport.items.iter().find(|clip| {
                    clip.track_id == left.track_id && clip.sequence_start == boundary
                })
            {
                ui.collapsing("Roll cut to next clip", |ui| {
                    rational(ui, "Move the cut by (seconds)", &mut self.projects.forms.roll_delta);
                    if ui.button("Apply roll").clicked() {
                        match self.projects.forms.roll_delta.value() {
                            Ok(delta) => self.mutate_project("clips.roll", json!({
                                "left_id":left_id,"right_id":right.id,"delta":delta,"link_policy":"expand"
                            }), ui.ctx()),
                            Err(error) => self.error = Some(error),
                        }
                    }
                });
            }
            self.project_slide_controls(ui, &group);
        });
        self.project_clip_effects(ui, &group);
        self.project_clip_transition(ui, &group);
        self.project_scenes(ui, &group, edit_ready);
        self.project_asset_log(ui, &group);
        self.timeline_clipboard_controls(ui, &group);
        self.project_source_relink(ui, &group);
        self.project_source_timecode(ui, &group);
        self.project_through_edit_controls(ui, &group);
        self.project_selected_clip_labels(ui, &group);
        self.project_inspector_availability(ui, &group);
        self.clip_rename_control(ui, &group, edit_ready);
        self.project_clip_gain(ui, &group, selected);
        self.project_clip_participation(ui, &group, selection_ready);
    }

    fn project_clip_participation(&mut self, ui: &mut egui::Ui, group: &Group, ready: bool) {
        use nw_domain::projects::clip_participation::{Enabled, Toggle};

        ui.collapsing("Clip contribution", |ui| {
            if group.clip.is_some() {
                ui.small(if group.clip_enabled {
                    "Inspected clip is enabled"
                } else {
                    "Inspected clip is disabled"
                });
            }
            ui.horizontal_wrapped(|ui| {
                for (enabled, label) in [
                    (Enabled::Set(true), "Enable"),
                    (Enabled::Set(false), "Disable"),
                    (Enabled::Toggle(Toggle::ToggleEach), "Toggle each"),
                ] {
                    if ui.add_enabled(ready, egui::Button::new(label)).clicked() {
                        self.project_edit_clips(ClipEdit::UpdateEnabled(enabled), ui.ctx());
                    }
                }
            });
        });
    }

    fn project_clip_gain(&mut self, ui: &mut egui::Ui, group: &Group, selected: bool) {
        use nw_domain::projects::clip_gain::{
            MAX_CLIP_GAIN_CENTIDB, MAX_GAIN_ADJUSTMENT_CENTIDB, MIN_CLIP_GAIN_CENTIDB, Mode,
        };

        let inspecting_audio = group.clip.is_some()
            && group
                .track
                .as_ref()
                .is_some_and(|track| track.kind == TrackKind::Audio);
        if !selected && !inspecting_audio {
            return;
        }
        let editable = self.project_clip_gain_targets(group).is_some();
        ui.collapsing("Clip gain", |ui| {
            if inspecting_audio {
                ui.label(format!(
                    "Inspected clip gain {:.2} dB",
                    f64::from(group.clip_gain_centidb) / 100.0
                ));
            }
            if !editable && self.project_ready() {
                ui.small("Choose unlocked audio clips to change their gain.");
            }
            ui.add_enabled_ui(editable, |ui| {
                let forms = &mut self.projects.forms;
                ui.horizontal_wrapped(|ui| {
                    ui.radio_value(&mut forms.clip_gain_mode, Mode::Set, "Set");
                    ui.radio_value(&mut forms.clip_gain_mode, Mode::Adjust, "Adjust");
                });
                let range = match forms.clip_gain_mode {
                    Mode::Set => MIN_CLIP_GAIN_CENTIDB..=MAX_CLIP_GAIN_CENTIDB,
                    Mode::Adjust => -MAX_GAIN_ADJUSTMENT_CENTIDB..=MAX_GAIN_ADJUSTMENT_CENTIDB,
                };
                ui.horizontal_wrapped(|ui| {
                    let label = ui.label("Hundredths of a dB");
                    ui.add(egui::DragValue::new(&mut forms.clip_gain_centidb).range(range))
                        .labelled_by(label.id);
                });
                let mode = forms.clip_gain_mode;
                let value = forms.clip_gain_centidb;
                if ui.button("Apply clip gain").clicked() {
                    self.apply_project_clip_gain(mode, value, ui.ctx());
                }
            });
        });
    }

    fn project_slide_controls(&mut self, ui: &mut egui::Ui, group: &Group) {
        let (Some(clip_id), Some(clip)) = (&group.view.clip, &group.clip) else {
            return;
        };
        if clip.locked {
            return;
        }
        let Ok(end) = clip.end() else { return };
        let left = group.viewport.items.iter().find(|neighbor| {
            neighbor.track_id == clip.track_id
                && neighbor.sequence_start.checked_add(neighbor.duration).ok()
                    == Some(clip.sequence_start)
        });
        let right =
            group.viewport.items.iter().find(|neighbor| {
                neighbor.track_id == clip.track_id && neighbor.sequence_start == end
            });
        let (Some(left), Some(right)) = (left, right) else {
            return;
        };
        ui.collapsing("Slide clip between neighbors", |ui| {
            rational(
                ui,
                "Shift clip by (seconds)",
                &mut self.projects.forms.slide_delta,
            );
            if ui.button("Apply slide").clicked() {
                match self.projects.forms.slide_delta.value() {
                    Ok(delta) => self.mutate_project(
                        "clips.slide",
                        json!({
                            "left_id":left.id,"clip_id":clip_id,"right_id":right.id,
                            "delta":delta,"link_policy":"expand"
                        }),
                        ui.ctx(),
                    ),
                    Err(error) => self.error = Some(error),
                }
            }
        });
    }
}
