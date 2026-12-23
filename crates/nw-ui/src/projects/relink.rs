//! Review exact candidate identity on the shared native and browser inspector.
use super::*;
use nw_domain::projects::{EntityId, relink as model, validate_id};

#[derive(Default)]
pub(super) struct Draft {
    pub(super) candidate: String,
    reviewed: Option<model::Review>,
}

impl WizApp {
    pub(super) fn project_source_relink(&mut self, ui: &mut egui::Ui, group: &Group) {
        let Some(source) = group
            .source
            .as_ref()
            .filter(|source| source["source_kind"] == "registered")
        else {
            return;
        };
        let (Some(source_id), Some(original)) =
            (source["id"].as_str(), source["asset_id"].as_str())
        else {
            return;
        };
        let ready = self.project_ready();
        let mut lookup = false;
        let mut apply = false;
        ui.collapsing("Relink registered source", |ui| {
            let draft = &mut self.projects.relink;
            ui.horizontal_wrapped(|ui| {
                ui.label("Candidate registered asset ID");
                if ui
                    .add_enabled(
                        ready,
                        egui::TextEdit::singleline(&mut draft.candidate)
                            .char_limit(36)
                            .desired_width(275.0),
                    )
                    .changed()
                {
                    draft.reviewed = None;
                }
            });
            lookup = ui
                .add_enabled(
                    ready && draft.candidate != original && validate_id(&draft.candidate).is_ok(),
                    egui::Button::new("Review exact relink"),
                )
                .clicked();
            if let Some(review) = &draft.reviewed {
                ui.label(format!(
                    "Exact bytes and probe match · physical stream {} · {} affected clips",
                    review.stream_index,
                    review.affected_clip_ids.len()
                ));
                ui.small(format!("Candidate {}", review.candidate_asset_id));
                if ui
                    .add_enabled(
                        ready && group.summary["read_only"] != true,
                        egui::Button::new("Apply reviewed relink"),
                    )
                    .clicked()
                {
                    apply = true;
                }
            }
        });
        if lookup {
            self.review_project_relink(group, source_id, ui.ctx());
        }
        if apply {
            self.apply_project_relink(ui.ctx());
        }
    }

    pub(super) fn review_project_relink(
        &mut self,
        group: &Group,
        source_id: &str,
        ctx: &egui::Context,
    ) {
        let params = Revision::parse(&group.key.revision).and_then(|revision| {
            let input = model::ReviewInput {
                source_id: EntityId::parse(source_id)?,
                candidate_asset_id: self.projects.relink.candidate.clone(),
                revision,
            };
            input.validate()?;
            serde_json::to_value(input)
                .map_err(|error| nw_domain::projects::invalid(error.to_string()))
        });
        match params {
            Ok(params) => {
                self.projects.relink.reviewed = None;
                self.query_with_project(
                    model::REVIEW,
                    params,
                    Some(ProjectRef {
                        id: group.key.project.clone(),
                        expected_revision: None,
                    }),
                    self.project_action(Phase::RelinkReview),
                    ctx,
                );
            }
            Err(error) => self.error = Some(error.message),
        }
    }

    pub(super) fn apply_project_relink(&mut self, ctx: &egui::Context) {
        let Some(input) = self
            .projects
            .relink
            .reviewed
            .as_ref()
            .map(model::Review::approval)
        else {
            return;
        };
        match serde_json::to_value(input) {
            Ok(params) => self.mutate_project(model::APPLY, params, ctx),
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    pub(super) fn accept_project_relink(
        &mut self,
        result: Value,
        request: &Request,
        receipt: Option<&str>,
    ) -> Result<(), String> {
        let review: model::Review =
            serde_json::from_value(result).map_err(|error| error.to_string())?;
        let input: model::ReviewInput =
            serde_json::from_value(request.params.clone()).map_err(|error| error.to_string())?;
        let group = self
            .projects
            .group
            .as_ref()
            .ok_or("Relink review has no active project")?;
        let source = group
            .source
            .as_ref()
            .ok_or("Relink review has no active source")?;
        if receipt.is_some()
            || request.command.id != model::REVIEW
            || review.schema_version != 1
            || request
                .project
                .as_ref()
                .map(|reference| reference.id.as_str())
                != Some(group.key.project.as_str())
            || review.project_id.as_str() != group.key.project
            || review.revision != input.revision
            || review.revision.to_string() != group.key.revision
            || review.source_id != input.source_id
            || source["id"].as_str() != Some(review.source_id.as_str())
            || review.candidate_asset_id != input.candidate_asset_id
            || review.candidate_asset_id != self.projects.relink.candidate
            || source["asset_id"] != review.original_asset_id
            || source["content_sha256"] != review.content_sha256
            || source["probe_sha256"] != review.probe_sha256
            || source["media_kind"] != json!(review.media_kind)
            || source["stream_index"].as_u64() != Some(u64::from(review.stream_index))
            || review.affected_clip_ids.len() > 128
            || review
                .affected_clip_ids
                .windows(2)
                .any(|pair| pair[0] >= pair[1])
            || !group.view.clip.as_deref().is_some_and(|id| {
                review
                    .affected_clip_ids
                    .iter()
                    .any(|clip| clip.as_str() == id)
            })
        {
            return Err(
                "Relink review differs from the displayed project, source or candidate".into(),
            );
        }
        review
            .approval()
            .validate()
            .map_err(|error| error.message)?;
        self.projects.relink.reviewed = Some(review);
        Ok(())
    }
}
