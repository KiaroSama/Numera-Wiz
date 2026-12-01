//! The shared marker inspector works from the committed sequence projection.
use super::*;
use nw_domain::projects::MarkerKind;

impl WizApp {
    pub(super) fn timeline_markers(&mut self, ui: &mut egui::Ui, group: &Group) {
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
                        let position = exact(marker.at);
                        if marker.kind == MarkerKind::Cue {
                            ui.label(format!("{position} · Cue · {}", marker.name));
                        } else {
                            ui.label(format!("{position} · {}", marker.name));
                        }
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
                self.projects.forms.marker_kind = marker.kind;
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
                let kind = &mut self.projects.forms.marker_kind;
                egui::ComboBox::from_label("Marker kind").selected_text(kind.label()).show_ui(ui, |ui| {
                    for choice in [MarkerKind::Standard, MarkerKind::Cue] {
                        ui.selectable_value(kind, choice, choice.label());
                    }
                });
                ui.label("Marker comment");
                ui.add(
                    egui::TextEdit::multiline(&mut self.projects.forms.marker_comment)
                        .char_limit(nw_domain::projects::MAX_MARKER_COMMENT_BYTES)
                        .desired_rows(2),
                );
                if editing && ui.button("Cancel edit").clicked() {
                    self.projects.clear_marker_edit();
                    return;
                }
                let submit = if editing { "Save marker" } else { "Add marker" };
                if ui.button(submit).clicked() {
                    let input = (self.projects.forms.marker_at.value(), self.projects.forms.marker_length.value());
                    match input {
                        (Ok(at), Ok(length)) => {
                            let mut params = json!({"sequence_id":sequence,"name":self.projects.forms.marker_name,
                                "at":at,"length":length,"color":self.projects.forms.marker_color});
                            let kind = self.projects.forms.marker_kind;
                            let comment = &self.projects.forms.marker_comment;
                            if editing || kind == MarkerKind::Cue {
                                params["kind"] = json!(kind);
                            }
                            if editing || !comment.is_empty() {
                                params["comment"] = json!(comment);
                            }
                            let command = if let Some(marker_id) = &self.projects.marker_edit {
                                params["marker_id"] = json!(marker_id);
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
            self.project_marker_navigation_buttons(ui, group);
        });
    }
}
