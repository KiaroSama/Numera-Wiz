//! Owner-approved plan and job review fields and retained receipt visibility.
use super::{Context, Service, named, value};
use nw_domain::{
    DomainError, Result,
    access::{AccessProfile, ObjectAction, ObjectKind},
    commands::{self, Request, Response},
    records::{Asset, Job, Plan},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::Path;

fn decode_legacy_plan(raw: Value, id: &str) -> Result<Plan> {
    let plan = nw_domain::plans::decode(raw)?;
    if plan.id != id {
        return Err(DomainError::new(
            "INVALID_PLAN",
            "Stored plan identity does not match its key",
        ));
    }
    Ok(plan)
}

impl Service {
    fn read_plan_document(&self, id: &str) -> Result<Value> {
        self.store
            .get(&named("plan", id)?)?
            .ok_or_else(DomainError::object_not_found)
    }

    pub(super) fn read_plan(
        &self,
        context: &Context,
        id: &str,
        action: ObjectAction,
    ) -> Result<Plan> {
        let raw = self.read_plan_document(id)?;
        let creator = raw
            .get("creator")
            .and_then(Value::as_str)
            .ok_or_else(DomainError::object_not_found)?;
        self.object_action(context, ObjectKind::Plan, id, creator, action)?;
        decode_legacy_plan(raw, id)
    }
    pub(super) fn inspect_plan(
        &self,
        context: &Context,
        request_id: &str,
        id: &str,
        policy: Option<&AccessProfile>,
    ) -> Result<Response> {
        let response = self
            .retained_plan_view(context, id, policy)
            .map(|result| Response::success(request_id, result).bounded());
        #[cfg(test)]
        if response.as_ref().is_ok_and(|reply| reply.ok) {
            self.preflight_started();
        }
        let current = self.policy(context)?;
        if current
            .as_ref()
            .map(|profile| (&profile.id, profile.revision))
            != policy.map(|profile| (&profile.id, profile.revision))
        {
            return Err(DomainError {
                retryable: true,
                ..DomainError::new(
                    "POLICY_CHANGED",
                    "Access changed while inspecting the plan; retry under current policy",
                )
            });
        }
        response
    }
    fn retained_plan_view(
        &self,
        context: &Context,
        id: &str,
        policy: Option<&AccessProfile>,
    ) -> Result<Value> {
        let raw = self.read_plan_document(id)?;
        let media = raw.get("envelope_version").is_some() || raw.get("payload_kind").is_some();
        let creator = raw.get("creator").and_then(Value::as_str);
        let creator = if media {
            creator
                .or_else(|| {
                    (raw["payload_kind"] == "media_v2")
                        .then(|| raw["payload"]["principal"].as_str())
                        .flatten()
                })
                .unwrap_or_default()
        } else {
            creator.ok_or_else(DomainError::object_not_found)?
        };
        Self::require_object_action(
            context,
            policy,
            ObjectKind::Plan,
            id,
            creator,
            ObjectAction::Read,
        )?;
        if !media {
            return value(&self.plan_review(context, &decode_legacy_plan(raw, id)?)?);
        }
        use nw_domain::media_execution::{ReviewedMediaPlan, decode_reviewed_media_plan};
        let plan = decode_reviewed_media_plan(
            &serde_json::to_string(&raw)
                .map_err(|error| DomainError::new("INVALID_PLAN", error.to_string()))?,
        )?;
        let (stored_id, project, view) = match &plan {
            ReviewedMediaPlan::V1(plan) => (
                &plan.id,
                &plan.payload.capture.project_id,
                value(plan.as_ref())?,
            ),
            ReviewedMediaPlan::V2(plan) => (
                &plan.id,
                &plan.payload.capture.project_id,
                value(plan.as_ref())?,
            ),
        };
        if stored_id.as_str() != id {
            return Err(DomainError::new("INVALID_PLAN", "Media plan key differs"));
        }
        self.read_project(context, project.as_str(), ObjectAction::Read)?;
        Ok(view)
    }
    pub(super) fn plan_review(
        &self,
        context: &Context,
        plan: &Plan,
    ) -> Result<nw_domain::views::PlanReview> {
        let policy = self.policy(context)?;
        let source_visible = policy.as_ref().is_none_or(|profile| {
            profile.allows_asset(&plan.source.creator)
                && profile
                    .read_roots
                    .iter()
                    .any(|root| Path::new(&plan.source.identity.path).starts_with(root))
        });
        let output_visible = policy.as_ref().is_none_or(|profile| {
            profile
                .write_roots
                .iter()
                .chain(&profile.read_roots)
                .any(|root| Path::new(&plan.output).starts_with(root))
        });
        let actions = [ObjectAction::Read, ObjectAction::Submit]
            .into_iter()
            .filter(|action| {
                policy.as_ref().is_none_or(|profile| {
                    profile.allows_object(ObjectKind::Plan, &plan.id, &plan.creator, *action)
                })
            })
            .collect();
        let mut review = nw_domain::views::PlanReview::new(
            plan,
            source_visible,
            output_visible,
            policy.is_none(),
            policy.as_ref().map_or(0, |profile| profile.revision),
            actions,
        );
        if !source_visible {
            return Ok(review);
        }
        // The owner reviews the retained sources even if their native paths have moved.
        let retained_source_visible = |source: &Asset| {
            policy.is_none()
                || (self.object(context, &source.id, &source.creator).is_ok()
                    && self
                        .path(context, Path::new(&source.identity.path), false)
                        .is_ok())
        };
        let mut first_output_index =
            nw_domain::track_append::first_added_output_index(&plan.resolution, &plan.added_tracks);
        for (slot, input) in plan.added_tracks.iter().enumerate() {
            if retained_source_visible(&input.source) {
                review
                    .added_tracks
                    .push(nw_domain::views::AddedTrackReview {
                        input_slot: slot + 1,
                        source_id: input.source.id.clone(),
                        source_sha256: input.source.identity.sha256.clone(),
                        first_output_index,
                        streams: input.tracks.clone(),
                    });
            }
            first_output_index += input.tracks.len();
        }
        if let Some(join) = &plan.media_join {
            let mut offset = nw_domain::time::Rational::ZERO;
            for (position, (source, duration)) in join.all(&plan.source).enumerate() {
                if retained_source_visible(source) {
                    review
                        .media_join
                        .push(nw_domain::media_join::SegmentReview {
                            position,
                            asset_id: source.id.clone(),
                            duration,
                            offset,
                        });
                }
                offset = offset.checked_add(duration)?;
            }
        }
        if let Some(burn) = &plan.subtitle_burn {
            use nw_domain::subtitle_burn::{BurnReview, SubtitleSource};
            let (embedded_subtitle_stream, external_subtitle_asset) = match &burn.subtitle {
                SubtitleSource::Embedded { stream_index } => (Some(*stream_index), None),
                SubtitleSource::External { source } => (
                    None,
                    retained_source_visible(source).then(|| source.id.clone()),
                ),
            };
            review.subtitle_burn = Some(BurnReview {
                video_stream: burn.video_stream,
                embedded_subtitle_stream,
                external_subtitle_asset,
                audio: burn.audio.clone(),
                color: burn.color,
                quality: burn.quality,
                font_sha256: burn.font.sha256.clone(),
            });
        }
        if let Some(cover) = &plan.cover_add
            && retained_source_visible(&cover.source)
        {
            let target = nw_domain::cover_add::target(&plan.source, &plan.output)?;
            review.cover_add = Some(cover.review_for(plan.resolution.streams.len() as u32, target));
        }
        if let Some(edit) = &plan.cover_edit {
            let target = nw_domain::cover_edit::target(&plan.source, &plan.output)?;
            let replacement_visible = edit
                .replacement()
                .is_some_and(|cover| retained_source_visible(&cover.source));
            review.cover_edit = Some(edit.review_for(replacement_visible, target));
        }
        Ok(review)
    }
    pub(super) fn job_view(
        &self,
        context: &Context,
        job: &Job,
    ) -> Result<nw_domain::views::JobView> {
        use nw_domain::views::{ArtifactView, ErrorView, JobView};
        let policy = self.policy(context)?;
        if policy.as_ref().is_some_and(|profile| {
            !profile.allows_object(ObjectKind::Job, &job.id, &job.creator, ObjectAction::Read)
        }) {
            return Err(DomainError::object_not_found());
        }
        let owner = policy.is_none();
        let actions = [ObjectAction::Read, ObjectAction::Control]
            .into_iter()
            .filter(|action| {
                policy.as_ref().is_none_or(|profile| {
                    profile.allows_object(ObjectKind::Job, &job.id, &job.creator, *action)
                })
            })
            .collect();
        let revision = policy.as_ref().map_or(0, |profile| profile.revision);
        let plan = self.plan_review(context, &job.plan)?;
        let current_revision = self
            .policy(context)?
            .as_ref()
            .map_or(0, |profile| profile.revision);
        if plan.policy_revision != revision || current_revision != revision {
            return Err(DomainError {
                retryable: true,
                ..DomainError::new(
                    "POLICY_CHANGED",
                    "Access changed while inspecting the job; retry under current policy",
                )
            });
        }
        Ok(JobView {
            native_nvidia_closure: job
                .native_nvidia_closure
                .as_ref()
                .filter(|_| owner)
                .cloned(),
            remux_progress: job.remux_progress.clone(),
            progress: job.progress.clone(),
            file_times: job
                .file_times
                .clone()
                .map(|value| nw_domain::views::FileTimeOutcomeView::new(value, owner)),
            id: job.id.clone(),
            state: job.state.clone(),
            plan,
            artifact: job.artifact.as_ref().map(|artifact| ArtifactView {
                path: policy
                    .as_ref()
                    .is_none_or(|profile| {
                        profile
                            .read_roots
                            .iter()
                            .any(|root| Path::new(&artifact.path).starts_with(root))
                    })
                    .then(|| artifact.path.clone()),
                bytes: artifact.bytes.clone(),
                sha256: artifact.sha256.clone(),
            }),
            verification: job.verification.clone(),
            error: job.error.as_ref().map(|error| ErrorView {
                code: error.code.clone(),
                message: owner.then(|| error.message.clone()),
                retryable: error.retryable,
            }),
            prepared_stages: owner.then(|| job.prepared_stages.clone()),
            policy_revision: revision,
            effective_actions: actions,
        })
    }
    pub(super) fn replay_view(
        &self,
        context: &Context,
        request: &Request,
        response: Response,
    ) -> Result<Response> {
        let Some(profile) = self.policy(context)? else {
            return Ok(response);
        };
        let readable = match request.command.id.as_str() {
            nw_domain::projects::import_place::COMMAND => {
                let asset_id = response
                    .result
                    .as_ref()
                    .and_then(|result| result["created"]["asset_id"].as_str())
                    .ok_or_else(|| {
                        DomainError::new("STORAGE_ERROR", "Imported asset receipt identity missing")
                    })?;
                let asset: Asset = self
                    .store
                    .get(&named("asset", asset_id)?)?
                    .ok_or_else(DomainError::object_not_found)?;
                self.project_receipt_readable(context, &response)?
                    && profile.allows_asset(&asset.creator)
                    && profile
                        .read_roots
                        .iter()
                        .any(|root| Path::new(&asset.identity.path).starts_with(root))
            }
            "projects.create"
            | "sequences.create"
            | nw_domain::projects::subsequence::COMMAND
            | "bins.add"
            | nw_domain::projects::BIN_UPDATE
            | nw_domain::projects::clip_rename::COMMAND
            | "clips.place"
            | "clips.place_patched"
            | "clips.move"
            | nw_domain::projects::clipboard::DUPLICATE
            | "clips.link"
            | "clips.unlink"
            | "clips.split"
            | nw_domain::projects::add_edit::COMMAND
            | "clips.join_through_edit"
            | nw_domain::projects::through_edits::JOIN
            | "clips.trim"
            | "clips.slip"
            | "clips.roll"
            | "clips.slide"
            | "clips.set_locked"
            | "clips.remove"
            | "tracks.set_enabled"
            | "tracks.set_locked"
            | "history.undo"
            | "history.redo"
            | "markers.place"
            | nw_domain::projects::MARKER_UPDATE
            | "markers.remove"
            | nw_domain::projects::notes::UPDATE
            | nw_domain::projects::asset_log::UPDATE
            | nw_domain::projects::asset_labels::UPDATE
            | nw_domain::projects::source_timecode::UPDATE
            | nw_domain::projects::relink::APPLY
            | nw_domain::projects::captions::UPDATE
            | nw_domain::projects::captions::SPLIT
            | nw_domain::projects::captions::RETIME
            | nw_domain::projects::captions::MERGE
            | nw_domain::projects::captions::REMOVE
            | nw_domain::projects::captions::ADD
            | nw_domain::projects::captions::MOVE
            | nw_domain::scene_analysis::APPLY_COMMAND
            | nw_domain::scene_analysis::PLACE_COMMAND
            | "timeline.remove_gap"
            | "mixer.set_track_gain"
            | "effects.add"
            | "effects.update"
            | "effects.remove"
            | nw_domain::projects::transitions::ADD
            | nw_domain::projects::transitions::REMOVE
            | "interchange.edl.import"
            | "interchange.otio.import"
            | "interchange.fcp7.import"
            | "interchange.fcpxml.import"
            | "interchange.aaf.import"
            | "interchange.omf.import" => self.project_receipt_readable(context, &response)?,
            nw_domain::projects::clipboard::APPLY_PICTURE_ATTRIBUTES
            | nw_domain::projects::clip_gain::COMMAND
            | nw_domain::projects::track_remove::COMMAND
            | nw_domain::projects::clip_participation::COMMAND => {
                profile.allows_command(&request.command.id)
                    && self.project_receipt_readable(context, &response)?
            }
            nw_domain::projects::asset_presets::SAVE
            | nw_domain::projects::asset_presets::RENAME
            | nw_domain::projects::asset_presets::REMOVE => {
                profile.allows_command(nw_domain::projects::asset_presets::LIST)
                    && profile.allows_command(&request.command.id)
            }
            "assets.register_folder" => self.folder_receipt_readable(context, &response)?,
            "assets.register" => {
                let asset: Asset = commands::parse(response.result.clone().ok_or_else(|| {
                    DomainError::new("STORAGE_ERROR", "Retained asset receipt has no result")
                })?)?;
                profile.allows_asset(&asset.creator)
                    && profile
                        .read_roots
                        .iter()
                        .any(|root| Path::new(&asset.identity.path).starts_with(root))
            }
            "batches.submit" | "batches.cancel" => {
                self.batch_receipt_readable(context, &response)?
            }
            _ => true,
        };
        if readable {
            return Ok(response);
        }
        let digest = hex::encode(Sha256::digest(
            serde_json::to_vec(&response.result)
                .map_err(|error| DomainError::new("SERIALIZATION_FAILED", error.to_string()))?,
        ));
        Ok(Response {
            request_id: request.request_id.clone(),
            ok: false,
            receipt_id: response.receipt_id.clone(),
            result: Some(
                json!({"receipt_id":response.receipt_id,"completion_state":match request.command.id.as_str() {
                    "batches.submit" => "accepted", "batches.cancel" => "cancel_request_committed", _ => "completed",
                },"result_digest":digest}),
            ),
            error: Some(DomainError::new(
                "RECEIPT_RESULT_RESTRICTED",
                "Original command was committed; protected result fields are no longer readable under current grants",
            )),
        })
    }
}
