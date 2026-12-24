//! Open projects and browse the captured bins and tracks.
use super::*;

impl WizApp {
    pub(super) fn project_catalog_ui(&mut self, ui: &mut egui::Ui) {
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
    pub(super) fn project_bins(&mut self, ui: &mut egui::Ui) {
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
        if group.view.asset_sort == asset_query::Sort::NameDesc {
            ui.small("Display name descending");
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
            view.clear_asset_view_options();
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
                    ui.horizontal_wrapped(|ui| {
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
                        self.project_bin_item_label(ui, item);
                    });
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
                view.clear_asset_view_options();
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
            .max_height(200.0)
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
        self.project_track_removal(ui, &group);
        self.project_notes(ui, &group);
        self.project_captions_controls(ui, &group);
        self.bin_rename_control(ui, &group, ready);
        self.project_bin_availability(ui, &group);
    }
}
