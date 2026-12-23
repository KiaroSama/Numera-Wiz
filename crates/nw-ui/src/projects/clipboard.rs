//! Copy and paste use the same captured selection and owner commands as the CLI.
use super::*;
use nw_domain::projects::{
    EntityId, LinkPolicy, TrackKind, clipboard as contract, effects::PictureEffect,
};

pub(super) struct PictureChoice {
    id: EntityId,
    capability: &'static str,
    selected: bool,
}

impl WizApp {
    pub(super) fn project_copy_clips(&mut self, ctx: &egui::Context) {
        self.capture_project_clipboard(None, ctx);
    }

    pub(super) fn capture_project_clipboard(&mut self, seed: Option<&str>, ctx: &egui::Context) {
        if !self.project_ready() {
            return;
        }
        let group = self.projects.group.as_ref().expect("Ready project");
        let result = (|| -> Result<_, nw_domain::DomainError> {
            let input = contract::CopyInput {
                sequence_id: EntityId::parse(
                    group
                        .view
                        .sequence
                        .clone()
                        .ok_or_else(|| nw_domain::projects::invalid("Select a sequence"))?,
                )?,
                revision: Revision::parse(&group.key.revision)?,
                clip_ids: seed
                    .map(|id| vec![id.to_owned()])
                    .or_else(|| self.project_clip_ids_for_navigation(group))
                    .unwrap_or_default()
                    .into_iter()
                    .map(EntityId::parse)
                    .collect::<nw_domain::Result<_>>()?,
                link_policy: LinkPolicy::Expand,
            };
            input.validate()?;
            serde_json::to_value(input)
                .map_err(|error| nw_domain::projects::invalid(error.to_string()))
        })();
        match result {
            Ok(params) => self.query_with_project(
                contract::COPY,
                params,
                Some(ProjectRef {
                    id: group.key.project.clone(),
                    expected_revision: None,
                }),
                self.project_action(Phase::CopyClips),
                ctx,
            ),
            Err(error) => self.error = Some(error.message),
        }
    }

    pub(super) fn accept_project_clipboard(
        &mut self,
        result: Value,
        request: &Request,
        receipt: Option<&str>,
    ) -> Result<(), String> {
        let group = self
            .projects
            .group
            .as_ref()
            .ok_or("Clipboard has no active project")?;
        let input: contract::CopyInput =
            serde_json::from_value(request.params.clone()).map_err(|error| error.to_string())?;
        let capture: contract::Capture =
            serde_json::from_value(result).map_err(|error| error.to_string())?;
        if receipt.is_some()
            || request.command.id != contract::COPY
            || request.project.as_ref().map(|project| project.id.as_str())
                != Some(group.key.project.as_str())
            || capture.project_id.as_str() != group.key.project
            || capture.source_revision != input.revision
            || capture.source_revision.to_string() != group.key.revision
            || capture.sequence_id != input.sequence_id
            || group.view.sequence.as_deref() != Some(capture.sequence_id.as_str())
            || capture.clip_ids != input.clip_ids
        {
            return Err("Clipboard does not match the active captured selection".into());
        }
        capture
            .paste(&group.key.project, capture.timeline_span.start)
            .map_err(|error| error.message)?;
        self.status = format!(
            "Copied {} linked timeline clip(s).",
            capture.linked_clip_ids.len()
        );
        self.projects.clipboard_picture_effects = if capture.clip_ids.len() == 1
            && selected_picture_clip(group) == Some(capture.clip_ids[0].as_str())
        {
            group
                .picture_effects
                .iter()
                .filter(|item| !matches!(item.effect, PictureEffect::DipToBlack { .. }))
                .map(|item| PictureChoice {
                    id: item.id.clone(),
                    capability: item.effect.capability_id(),
                    selected: true,
                })
                .collect()
        } else {
            Vec::new()
        };
        self.projects.clipboard = Some(capture);
        Ok(())
    }

    fn clipboard_for<'a>(&'a self, group: &Group) -> Option<&'a contract::Capture> {
        self.projects.clipboard.as_ref().filter(|capture| {
            capture.project_id.as_str() == group.key.project
                && group.view.sequence.as_deref() == Some(capture.sequence_id.as_str())
        })
    }

    pub(super) fn project_duplicate_clips(&mut self, paste: bool, ctx: &egui::Context) {
        if !self.project_ready() {
            return;
        }
        let group = self.projects.group.as_ref().expect("Ready project");
        let result = self
            .projects
            .forms
            .preview_at
            .value()
            .and_then(|at| {
                if paste {
                    self.clipboard_for(group)
                        .ok_or("Copy clips from this sequence first")?
                        .paste(&group.key.project, at)
                        .map_err(|error| error.message)
                } else {
                    let sequence = group.view.sequence.clone().ok_or("Select a sequence")?;
                    let clip_ids = self
                        .project_clip_targets(false)
                        .ok_or("Select editable clips")?;
                    let input = contract::DuplicateInput {
                        sequence_id: EntityId::parse(sequence).map_err(|error| error.message)?,
                        sequence_start: at,
                        clip_ids: clip_ids
                            .into_iter()
                            .map(EntityId::parse)
                            .collect::<nw_domain::Result<_>>()
                            .map_err(|error| error.message)?,
                        link_policy: LinkPolicy::Expand,
                        collision: "reject".into(),
                        clipboard_digest: None,
                    };
                    input.validate().map_err(|error| error.message)?;
                    Ok(input)
                }
            })
            .and_then(|input| serde_json::to_value(input).map_err(|error| error.to_string()));
        match result {
            Ok(params) => self.mutate_project(contract::DUPLICATE, params, ctx),
            Err(error) => self.error = Some(error),
        }
    }

    pub(super) fn paste_clipboard_picture_effects(&mut self, ctx: &egui::Context) {
        if !self.project_ready() {
            return;
        }
        let group = self.projects.group.as_ref().expect("Ready group");
        let result = (|| -> Result<Value, String> {
            let clip = selected_picture_clip(group).ok_or("Select a destination video clip")?;
            let source = self
                .clipboard_for(group)
                .filter(|capture| capture.source_revision.to_string() == group.key.revision)
                .ok_or("Copy the source picture effects again at the displayed revision")?;
            let input = contract::ApplyPictureAttributes {
                source: source.clone(),
                target_clip_id: EntityId::parse(clip).map_err(|error| error.message)?,
                effect_ids: self
                    .projects
                    .clipboard_picture_effects
                    .iter()
                    .filter(|choice| choice.selected)
                    .map(|choice| choice.id.clone())
                    .collect(),
            };
            input.validate().map_err(|error| error.message)?;
            serde_json::to_value(input).map_err(|error| error.to_string())
        })();
        match result {
            Ok(params) => self.mutate_project(contract::APPLY_PICTURE_ATTRIBUTES, params, ctx),
            Err(error) => self.error = Some(error),
        }
    }

    fn picture_clipboard_controls(
        &mut self,
        ui: &mut egui::Ui,
        group: &Group,
        ready: bool,
        editable: bool,
    ) {
        let current_clip = selected_picture_clip(group);
        if let Some(clip) = current_clip
            && group
                .picture_effects
                .iter()
                .any(|item| !matches!(item.effect, PictureEffect::DipToBlack { .. }))
            && ui
                .add_enabled(ready, egui::Button::new("Copy picture effects"))
                .clicked()
        {
            self.capture_project_clipboard(Some(clip), ui.ctx());
        }
        if self.projects.clipboard_picture_effects.is_empty() {
            return;
        }
        let Some(source) = self.clipboard_for(group) else {
            return;
        };
        if source.source_revision.to_string() != group.key.revision {
            ui.label("Copy the source picture effects again at the displayed revision.");
            return;
        }
        let other_clip = current_clip.is_some_and(|clip| source.clip_ids[0].as_str() != clip);
        ui.label("Choose the copied effects to append to another video clip.");
        for (index, choice) in self
            .projects
            .clipboard_picture_effects
            .iter_mut()
            .enumerate()
        {
            ui.push_id(choice.id.as_str(), |ui| {
                ui.checkbox(
                    &mut choice.selected,
                    format!("{} · {}", index + 1, choice.capability),
                );
            });
        }
        let selected = self
            .projects
            .clipboard_picture_effects
            .iter()
            .any(|choice| choice.selected);
        let unlocked = group.clip.as_ref().is_some_and(|clip| !clip.locked)
            && group.track.as_ref().is_some_and(|track| !track.locked)
            && group
                .sequence
                .as_ref()
                .is_some_and(|sequence| !sequence.locked);
        if ui
            .add_enabled(
                editable && other_clip && selected && unlocked,
                egui::Button::new("Paste picture effects"),
            )
            .clicked()
        {
            self.paste_clipboard_picture_effects(ui.ctx());
        }
    }

    pub(super) fn timeline_clipboard_controls(&mut self, ui: &mut egui::Ui, group: &Group) {
        if group.sequence.is_none() {
            return;
        }
        let ready = self.project_ready();
        let editable = ready && group.summary["read_only"] != true;
        ui.collapsing("Timeline clipboard", |ui| {
            let selection = self.project_clip_ids_for_navigation(group);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        ready && selection.is_some(),
                        egui::Button::new("Copy clips"),
                    )
                    .clicked()
                {
                    self.project_copy_clips(ui.ctx());
                }
                if ui
                    .add_enabled(
                        editable && selection.is_some(),
                        egui::Button::new("Duplicate at playhead"),
                    )
                    .clicked()
                {
                    self.project_duplicate_clips(false, ui.ctx());
                }
                if ui
                    .add_enabled(
                        editable && self.clipboard_for(group).is_some(),
                        egui::Button::new("Paste at playhead"),
                    )
                    .clicked()
                {
                    self.project_duplicate_clips(true, ui.ctx());
                }
            });
            if let Some(capture) = self.clipboard_for(group) {
                ui.label(format!(
                    "{} copied clips · revision {}",
                    capture.linked_clip_ids.len(),
                    capture.source_revision
                ));
                if ui.button("Copy clipboard JSON").clicked() {
                    match serde_json::to_string_pretty(capture) {
                        Ok(document) => ui.ctx().copy_text(document),
                        Err(error) => self.error = Some(error.to_string()),
                    }
                }
            }
            self.picture_clipboard_controls(ui, group, ready, editable);
        });
    }
}

fn selected_picture_clip(group: &Group) -> Option<&str> {
    if !group.clip_enabled || group.track.as_ref()?.kind != TrackKind::Video {
        return None;
    }
    group.clip.as_ref()?;
    group.view.clip.as_deref()
}
