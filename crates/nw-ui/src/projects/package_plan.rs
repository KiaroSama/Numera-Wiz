use super::*;
use nw_domain::{
    media::MAX_CLIPS,
    projects::package_plan::{
        COMMAND, IssueReason, MAX_CONTENT_REVIEW_BYTES, MAX_DIRECT_ASSETS, Preview,
    },
};

impl WizApp {
    pub(super) fn collection_preview_controls(
        &mut self,
        ui: &mut egui::Ui,
        group: &Group,
        sequence: &str,
    ) {
        ui.collapsing("Collection preview", |ui| {
            let ready = self.project_ready();
            for (verify_content, label) in [
                (false, "List registered sources"),
                (true, "Verify registered file contents"),
            ] {
                if ui.add_enabled(ready, egui::Button::new(label)).clicked() {
                    self.projects.package_preview = None;
                    let mut params =
                        json!({"sequence_id": sequence, "revision": group.key.revision});
                    if verify_content {
                        params["verify_content"] = json!(true);
                    }
                    self.query_with_project(
                        COMMAND,
                        params,
                        Some(ProjectRef {
                            id: group.key.project.clone(),
                            expected_revision: None,
                        }),
                        self.project_action(Phase::PackagePlan),
                        ui.ctx(),
                    );
                }
            }
            if let Some(preview) = &self.projects.package_preview {
                ui.label(format!(
                    "{} registered source files · {} generated clips",
                    preview.sources.len(),
                    preview.generated_clip_count
                ));
                if let Some(review) = &preview.content_review {
                    ui.label(format!(
                        "{} bytes checked · {} unresolved clip dependencies",
                        review.checked_bytes,
                        review.issues.len()
                    ));
                    egui::ScrollArea::vertical()
                        .id_salt("collection-content-issues")
                        .max_height(160.0)
                        .show(ui, |ui| {
                            for issue in &review.issues {
                                let reason = match issue.reason {
                                    IssueReason::Unavailable => "Source unavailable",
                                    IssueReason::SourceChanged => "Source changed",
                                    IssueReason::UnsupportedDependency => {
                                        "Dependency cannot be collected in this preview"
                                    }
                                    IssueReason::ByteBudget => "Source exceeds review byte budget",
                                };
                                ui.label(format!("Clip {} · {reason}", issue.clip_id.as_str()));
                            }
                        });
                }
                if ui.button("Copy collection preview JSON").clicked() {
                    match serde_json::to_string_pretty(preview) {
                        Ok(text) => ui.ctx().copy_text(text),
                        Err(error) => self.error = Some(error.to_string()),
                    }
                }
            }
        });
    }

    pub(super) fn accept_collection_preview(
        &mut self,
        result: Value,
        request: &Request,
        receipt: Option<&str>,
    ) -> Result<(), String> {
        let preview: Preview = serde_json::from_value(result).map_err(|error| error.to_string())?;
        let group = self
            .projects
            .group
            .as_ref()
            .ok_or("No displayed collection sequence")?;
        if preview.project_id.as_str() != group.key.project
            || group.view.sequence.as_deref() != Some(preview.sequence_id.as_str())
            || preview.revision.to_string() != group.key.revision
            || request.command.id != COMMAND
            || request
                .project
                .as_ref()
                .is_none_or(|project| project.id != preview.project_id.as_str())
            || request.params["sequence_id"] != preview.sequence_id.as_str()
            || request.params["revision"] != preview.revision.to_string()
            || request.params["verify_content"]
                .as_bool()
                .unwrap_or_default()
                != preview.content_review.is_some()
            || receipt.is_some()
            || preview.sources.len() > MAX_DIRECT_ASSETS
            || preview.content_review.as_ref().is_some_and(|review| {
                review.issues.len() > MAX_CLIPS
                    || !review
                        .checked_bytes
                        .parse::<u64>()
                        .is_ok_and(|bytes| bytes <= MAX_CONTENT_REVIEW_BYTES)
            })
        {
            return Err(
                "Collection preview differs from the displayed sequence or revision".into(),
            );
        }
        self.projects.package_preview = Some(preview);
        Ok(())
    }
}
