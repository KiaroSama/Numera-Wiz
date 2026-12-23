//! Source patches capture streams, destination lanes, exact marks and a placement policy.
use super::{forms::ExactForm, widgets::rational, *};
use nw_domain::{
    media::asset_relative_source_time,
    mux::StreamKind,
    projects::{EntityId, PlacePatchedInput, SourcePatch, SourcePatchCollision, SourceSpan},
};

struct PatchRow {
    stream: u32,
    kind: TrackKind,
    track: Option<EntityId>,
    start: ExactForm,
    end: ExactForm,
    offset: ExactForm,
}

pub(super) struct Draft {
    asset: Option<String>,
    rows: Vec<PatchRow>,
    collision: SourcePatchCollision,
    sync_tracks: BTreeSet<EntityId>,
    markers: BTreeSet<EntityId>,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            asset: None,
            rows: Vec::new(),
            collision: SourcePatchCollision::Reject,
            sync_tracks: BTreeSet::new(),
            markers: BTreeSet::new(),
        }
    }
}

impl Draft {
    fn add_stream(&mut self, asset: &Asset, index: u32, forms: &Forms) -> Result<(), String> {
        let stream = asset
            .probe
            .streams
            .iter()
            .find(|stream| stream.index == index)
            .ok_or("Choose a physical source stream")?;
        let kind = match stream.kind {
            StreamKind::Video if !stream.attached_picture() => TrackKind::Video,
            StreamKind::Audio => TrackKind::Audio,
            _ => return Err("Choose an ordinary picture or audio stream".into()),
        };
        let convert = |field: &ExactForm| {
            if forms.asset_relative {
                return field.clone();
            }
            field
                .value()
                .ok()
                .and_then(|time| asset_relative_source_time(asset, index, time).ok())
                .map_or_else(
                    || ExactForm::new("", "1"),
                    |time| {
                        ExactForm::new(
                            &time.numerator().to_string(),
                            &time.denominator().to_string(),
                        )
                    },
                )
        };
        self.rows.push(PatchRow {
            stream: index,
            kind,
            track: None,
            start: convert(&forms.source_start),
            end: convert(&forms.source_end),
            offset: ExactForm::new("0", "1"),
        });
        Ok(())
    }

    fn input(
        &self,
        group: &Group,
        at: Rational,
        collision: SourcePatchCollision,
    ) -> Result<PlacePatchedInput, String> {
        let sequence = group.view.sequence.as_ref().ok_or("Select a sequence")?;
        let mut patches = Vec::new();
        for row in &self.rows {
            patches.push(SourcePatch {
                stream_index: row.stream,
                track_id: row
                    .track
                    .clone()
                    .ok_or("Choose a destination for every source stream")?,
                source_range: SourceSpan {
                    start: row.start.value()?,
                    end: row.end.value()?,
                },
                offset: row.offset.value()?,
            });
        }
        let mut input = PlacePatchedInput {
            sequence_id: EntityId::parse(sequence.clone()).map_err(|error| error.message)?,
            asset_id: self.asset.clone().ok_or("Select a registered source")?,
            sequence_start: at,
            patches,
            collision,
            sync_track_ids: Vec::new(),
            shift_marker_ids: Vec::new(),
        };
        if collision == SourcePatchCollision::Insert {
            input.sync_track_ids.extend(
                self.sync_tracks
                    .iter()
                    .filter(|track_id| {
                        !input
                            .patches
                            .iter()
                            .any(|patch| patch.track_id == **track_id)
                    })
                    .cloned(),
            );
            input.shift_marker_ids.extend(self.markers.iter().cloned());
        }
        input.validate().map_err(|error| error.message)?;
        Ok(input)
    }

    fn rows(&mut self, ui: &mut egui::Ui, group: &Group) {
        let mut remove = None;
        for row in &mut self.rows {
            ui.push_id(("source-patch", row.stream), |ui| {
                ui.horizontal(|ui| {
                    ui.label(format!("{:?} stream {}", row.kind, row.stream));
                    if ui.button("Remove patch").clicked() {
                        remove = Some(row.stream);
                    }
                });
                let name = row
                    .track
                    .as_ref()
                    .and_then(|id| group.tracks.items.iter().find(|track| track.id == *id))
                    .map_or("Choose destination", |track| track.name.as_str());
                egui::ComboBox::from_id_salt("destination-track")
                    .selected_text(name)
                    .show_ui(ui, |ui| {
                        for track in group
                            .tracks
                            .items
                            .iter()
                            .filter(|track| track.kind == row.kind && !track.locked)
                        {
                            ui.selectable_value(
                                &mut row.track,
                                Some(track.id.clone()),
                                &track.name,
                            );
                        }
                    });
                rational(ui, "Source In", &mut row.start);
                rational(ui, "Source Out", &mut row.end);
                rational(ui, "Sequence offset", &mut row.offset);
            });
        }
        if let Some(stream) = remove {
            self.rows.retain(|row| row.stream != stream);
        }
    }
}

impl WizApp {
    pub(super) fn place_source_patch_from_shortcut(
        &mut self,
        asset: &Asset,
        collision: SourcePatchCollision,
        ctx: &egui::Context,
    ) {
        let Some(group) = self.projects.group.as_ref() else {
            return;
        };
        let draft = &self.projects.source_patch;
        if draft.asset.as_deref() != Some(asset.id.as_str()) || draft.rows.is_empty() {
            self.status = "Choose source streams and their destination tracks first.".into();
            return;
        }
        let params = self
            .projects
            .forms
            .preview_at
            .value()
            .and_then(|at| draft.input(group, at, collision))
            .and_then(|input| serde_json::to_value(input).map_err(|error| error.to_string()));
        match params {
            Ok(params) => self.mutate_project("clips.place_patched", params, ctx),
            Err(error) => self.error = Some(error),
        }
    }

    pub(super) fn source_patch_controls(&mut self, ui: &mut egui::Ui, asset: &Asset) -> bool {
        let ready = self.project_ready();
        let Some(group) = self.projects.group.clone() else {
            return false;
        };
        if self.projects.source_patch.asset.as_deref() != Some(asset.id.as_str()) {
            self.projects.source_patch = Draft {
                asset: Some(asset.id.clone()),
                ..Draft::default()
            };
        }
        let draft = &mut self.projects.source_patch;
        let mut placement = None;
        egui::CollapsingHeader::new("Source patches").show(ui, |ui| {
            ui.add_enabled_ui(ready, |ui| {
                ui.small("Source In and Out use seconds from the asset start.");
                if let Some(stream) = self.projects.stream
                    && ui
                        .add_enabled(
                            draft.rows.len() < 8
                                && !draft.rows.iter().any(|row| row.stream == stream),
                            egui::Button::new("Patch selected stream"),
                        )
                        .clicked()
                    && let Err(error) = draft.add_stream(asset, stream, &self.projects.forms)
                {
                    self.error = Some(error);
                }
                draft.rows(ui, &group);
                if draft.rows.is_empty() {
                    return;
                }
                ui.horizontal(|ui| {
                    ui.selectable_value(
                        &mut draft.collision,
                        SourcePatchCollision::Reject,
                        "Place in empty space",
                    );
                    ui.selectable_value(
                        &mut draft.collision,
                        SourcePatchCollision::Insert,
                        "Insert",
                    );
                    ui.selectable_value(
                        &mut draft.collision,
                        SourcePatchCollision::Overwrite,
                        "Overwrite",
                    );
                });
                if draft.collision == SourcePatchCollision::Insert {
                    egui::CollapsingHeader::new("Additional tracks and markers").show(ui, |ui| {
                        for track in group.tracks.items.iter().filter(|track| {
                            !track.locked
                                && !draft
                                    .rows
                                    .iter()
                                    .any(|row| row.track.as_ref() == Some(&track.id))
                        }) {
                            set_checkbox(ui, &mut draft.sync_tracks, &track.id, &track.name);
                        }
                        if let Some(page) = &self.projects.marker_page {
                            for marker in &page.items {
                                set_checkbox(ui, &mut draft.markers, &marker.id, &marker.name);
                            }
                        }
                    });
                }
                if ui.button("Place patched streams").clicked() {
                    placement = Some(
                        self.projects
                            .forms
                            .sequence_start
                            .value()
                            .and_then(|at| draft.input(&group, at, draft.collision))
                            .map(|input| (input, false)),
                    );
                }
                if group.view.show_lanes
                    && ui.button("Drag patched streams in track lanes").clicked()
                {
                    placement = Some(
                        draft
                            .input(&group, Rational::ZERO, draft.collision)
                            .map(|input| (input, true)),
                    );
                }
            });
        });
        match placement {
            Some(Ok((input, true))) => {
                self.projects.armed_source = Some(lanes::ArmedSource::patched(
                    format!("{} patched streams", input.patches.len()),
                    input,
                ));
                self.status = "Drag the captured streams onto a patched lane.".into();
                true
            }
            Some(Ok((input, false))) => {
                match serde_json::to_value(input) {
                    Ok(params) => self.mutate_project("clips.place_patched", params, ui.ctx()),
                    Err(error) => self.error = Some(error.to_string()),
                }
                false
            }
            Some(Err(error)) => {
                self.error = Some(error);
                false
            }
            None => false,
        }
    }
}

fn set_checkbox(ui: &mut egui::Ui, ids: &mut BTreeSet<EntityId>, id: &EntityId, label: &str) {
    let mut checked = ids.contains(id);
    if ui
        .add_enabled(
            checked || ids.len() < 16,
            egui::Checkbox::new(&mut checked, label),
        )
        .changed()
    {
        if checked {
            ids.insert(id.clone());
        } else {
            ids.remove(id);
        }
    }
}
