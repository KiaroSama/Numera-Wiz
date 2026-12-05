//! Freeze and validate reviewed stream-copy plans and their authorization.
use super::{
    Engine, admit_matroska, audio_edit, audio_normalization, avc_export, cover_add, cover_edit,
    lower_with_additions, media_join, muxing::lower_legacy_remux, output_profile::OutputProfile,
    packet_cut, plan_digest, publication::reviewed_parent, registered_object, subrip_extract,
    subtitle_burn, track_append, video_retime, video_signaling,
};
use nw_domain::{
    DomainError, Result,
    mux::{self, CleanAction, CleanIntent, Stream},
    plans::{CollisionPolicy, ReviewedReplacement},
    records::{Asset, Plan},
};
use nw_platform::files;
use std::path::{Path, PathBuf};
use uuid::Uuid;

struct ReviewTarget {
    path: PathBuf,
    replacement: Option<ReviewedReplacement>,
}

impl Engine {
    pub fn clean_plan(
        &self,
        asset: Asset,
        output: &Path,
        intent: &CleanIntent,
        creator: &str,
    ) -> Result<Plan> {
        self.clean_plan_at(asset, output, intent, creator, nw_platform::epoch_seconds())
    }
    pub fn clean_plan_at(
        &self,
        asset: Asset,
        output: &Path,
        intent: &CleanIntent,
        creator: &str,
        now: u64,
    ) -> Result<Plan> {
        self.clean_plan_with_file_times_at(
            asset,
            output,
            intent,
            nw_domain::file_times::FileTimeRequest::default(),
            creator,
            now,
        )
    }
    pub fn clean_plan_with_file_times_at(
        &self,
        asset: Asset,
        output: &Path,
        intent: &CleanIntent,
        file_times: nw_domain::file_times::FileTimeRequest,
        creator: &str,
        now: u64,
    ) -> Result<Plan> {
        self.review_stream_copy(asset, output, file_times, creator, now, |streams| {
            mux::resolve(streams, intent)
        })
    }

    pub fn clean_plan_replacing_at(
        &self,
        asset: Asset,
        target: ReviewedReplacement,
        intent: &CleanIntent,
        file_times: nw_domain::file_times::FileTimeRequest,
        creator: &str,
        now: u64,
    ) -> Result<Plan> {
        let path = files::output_candidate(Path::new(&target.identity.path))?;
        if path != Path::new(&target.identity.path) {
            return Err(DomainError::new(
                "TARGET_CHANGED",
                "Reviewed output path moved",
            ));
        }
        let output = ReviewTarget {
            path,
            replacement: Some(target),
        };
        self.review_canonical_output(asset, output, file_times, creator, now, |streams| {
            mux::resolve(streams, intent).map(|resolution| (resolution, None))
        })
    }

    pub fn extract_plan_at(
        &self,
        asset: Asset,
        output: &Path,
        stream_index: u32,
        creator: &str,
        now: u64,
    ) -> Result<Plan> {
        let profile = match OutputProfile::from_output(output) {
            Ok(profile @ (OutputProfile::Matroska | OutputProfile::SubRip)) => profile,
            _ => {
                return Err(DomainError::new(
                    "CONTAINER_UNQUALIFIED",
                    "Select .mkv, .mka for audio, or .srt for original SubRip subtitles",
                ));
            }
        };
        self.review_stream_copy(
            asset,
            output,
            nw_domain::file_times::FileTimeRequest::default(),
            creator,
            now,
            |streams| {
                if profile == OutputProfile::SubRip {
                    subrip_extract::resolve(streams, stream_index)
                } else {
                    mux::extract_one(streams, stream_index)
                }
            },
        )
    }

    pub(super) fn review_stream_copy(
        &self,
        asset: Asset,
        output: &Path,
        file_times: nw_domain::file_times::FileTimeRequest,
        creator: &str,
        now: u64,
        resolve: impl FnOnce(&[Stream]) -> Result<mux::CleanResolution>,
    ) -> Result<Plan> {
        self.review_resolved_output(asset, output, file_times, creator, now, |streams| {
            resolve(streams).map(|resolution| (resolution, None))
        })
    }

    pub fn companion_copy_plan_at(
        &self,
        asset: Asset,
        target: (&Path, Option<ReviewedReplacement>),
        file_times: nw_domain::file_times::FileTimeRequest,
        creator: &str,
        now: u64,
        source: nw_domain::ingest::FolderCompanionSource,
    ) -> Result<Plan> {
        let (output, replacement) = target;
        let path = if replacement.is_some() {
            let path = files::output_candidate(output)?;
            if path != output {
                return Err(DomainError::new(
                    "TARGET_CHANGED",
                    "Reviewed output path moved",
                ));
            }
            path
        } else {
            files::output_path(output)?
        };
        let target = ReviewTarget { path, replacement };
        let mut plan =
            self.review_canonical_output(asset, target, file_times, creator, now, |_| {
                Ok((
                    mux::CleanResolution {
                        action: CleanAction::CopyUnchanged,
                        streams: Vec::new(),
                        outcomes: Vec::new(),
                        reasons: vec!["Copy the retained companion's exact bytes".into()],
                        warnings: Vec::new(),
                        preservation: mux::Preservation::default(),
                        metadata_patch: None,
                        chapter_import: None,
                    },
                    None,
                ))
            })?;
        plan.required_rights
            .as_mut()
            .expect("Native copy review has captured rights")
            .source_read
            .purpose = nw_domain::plans::SourcePurpose::RetainedFolderCompanion { source };
        plan.verification_scope = "retained_folder_companion_verified_bytes".into();
        plan.hash = plan_digest(&plan)?;
        self.validate_plan(&plan)?;
        Ok(plan)
    }

    pub(super) fn review_resolved_output(
        &self,
        asset: Asset,
        output: &Path,
        file_times: nw_domain::file_times::FileTimeRequest,
        creator: &str,
        now: u64,
        resolve: impl FnOnce(&[Stream]) -> Result<(mux::CleanResolution, Option<OutputProfile>)>,
    ) -> Result<Plan> {
        let target = ReviewTarget {
            path: files::output_path(output)?,
            replacement: None,
        };
        self.review_canonical_output(asset, target, file_times, creator, now, resolve)
    }

    fn review_canonical_output(
        &self,
        mut asset: Asset,
        target: ReviewTarget,
        file_times: nw_domain::file_times::FileTimeRequest,
        creator: &str,
        now: u64,
        resolve: impl FnOnce(&[Stream]) -> Result<(mux::CleanResolution, Option<OutputProfile>)>,
    ) -> Result<Plan> {
        let object = registered_object(&asset)?.clone();
        let source_stamp = files::SourceStamp::capture_resolved(Path::new(&asset.identity.path))?;
        source_stamp.require_object(&object)?;
        let ReviewTarget {
            path: output,
            replacement,
        } = target;
        if output == Path::new(&asset.identity.path)
            || replacement
                .as_ref()
                .is_some_and(|target| target.object == object)
        {
            return Err(DomainError::new(
                "SOURCE_OUTPUT_ALIAS",
                "Output must be distinct from the source",
            ));
        }
        let (resolution, requested_profile) = resolve(&asset.probe.streams)?;
        let profile = if resolution.action == CleanAction::Remux {
            let profile = match requested_profile {
                Some(profile) => profile,
                None => OutputProfile::from_output(&output)?,
            };
            profile.admit(&asset, &resolution)?;
            if profile == OutputProfile::Matroska {
                admit_matroska(&output, &resolution.streams)?;
            }
            profile
        } else {
            OutputProfile::Matroska
        };
        if resolution.action == CleanAction::CopyUnchanged
            && Path::new(&asset.identity.path)
                .extension()
                .and_then(|value| value.to_str())
                .map(str::to_ascii_lowercase)
                != output
                    .extension()
                    .and_then(|value| value.to_str())
                    .map(str::to_ascii_lowercase)
        {
            return Err(DomainError::new(
                "CONTAINER_CHANGE_REQUIRED",
                "Byte copy requires the original container extension",
            ));
        }
        let args = if resolution.action == CleanAction::Remux {
            lower_with_additions(&asset, &resolution, profile, &[])?
        } else {
            vec![]
        };
        let mut required_rights = nw_domain::plans::RequiredRights::native(
            asset.identity.clone(),
            files::path_text(&output)?,
        );
        required_rights.source_read.object = Some(object);
        required_rights.output_create.parent_object = Some(
            files::DirectoryStamp::capture_resolved(
                output.parent().expect("Resolved output parent"),
            )?
            .object_identity()?,
        );
        if let Some(target) = replacement {
            if required_rights.output_create.parent_object.as_ref() != Some(&target.parent) {
                return Err(DomainError::new(
                    "TARGET_CHANGED",
                    "Reviewed output parent changed",
                ));
            }
            required_rights.output_create.collision_policy = CollisionPolicy::ReplaceReviewed;
            required_rights.output_create.reviewed_replacement = Some(target);
        }
        let file_times = if resolution.action == CleanAction::Skip {
            None
        } else {
            Some(nw_platform::file_times::plan(&source_stamp, file_times)?)
        };
        if resolution.chapter_import.is_none() {
            // Duration participates in the reviewed contract only for chapter imports.
            asset.probe.container_duration = None;
        }
        source_stamp.revalidate()?;
        let mut plan = Plan {
            cover_add: None,
            cover_edit: None,
            video_signaling: None,
            video_sample_aspect_ratio: None,
            audio_normalization: Vec::new(),
            packet_cut: None,
            subtitle_burn: None,
            audio_edit: None,
            media_join: None,
            video_retime: None,
            avc_export: None,
            nvidia_binding: None,
            added_tracks: Vec::new(),
            execution_limits: Some(nw_domain::execution::CleanupLimits::default()),
            file_times,
            schema_version: 2,
            required_rights: Some(required_rights),
            creation_audit: Some(nw_domain::plans::CreationAudit {
                principal: creator.into(),
                policy_revision: 0,
            }),
            id: Uuid::new_v4().to_string(),
            creator: creator.into(),
            hash: String::new(),
            source: asset,
            output: files::path_text(&output)?,
            ffmpeg: self.ffmpeg.clone(),
            ffprobe: self.ffprobe.clone(),
            resolution,
            argv_template: args,
            created_at: now.to_string(),
            expires_at: now
                .checked_add(1800)
                .ok_or_else(|| DomainError::new("RESOURCE_LIMIT", "Plan clock range exhausted"))?
                .to_string(),
            verification_scope: profile.scope().into(),
        };
        plan.hash = plan_digest(&plan)?;
        Ok(plan)
    }
    pub fn validate_plan(&self, plan: &Plan) -> Result<()> {
        let rights = nw_domain::plans::validate_requirements(plan)?;
        if let Some(policy) = &plan.file_times {
            policy.validate()?;
        }
        registered_object(&plan.source)?;
        reviewed_parent(plan)?;
        if plan_digest(plan)? != plan.hash {
            return Err(DomainError::new(
                "INVALID_PLAN",
                "Stored plan hash mismatch",
            ));
        }
        let profile = if let Some(encode) = &plan.avc_export {
            avc_export::profile(encode, Path::new(&plan.output))?
        } else if plan.cover_add.is_some() {
            cover_add::profile(&plan.source, Path::new(&plan.output))?
        } else if plan.cover_edit.is_some() {
            cover_edit::profile(&plan.source, Path::new(&plan.output))?
        } else if plan.resolution.action == CleanAction::Remux {
            track_append::reviewed_profile(plan)?
        } else {
            OutputProfile::Matroska
        };
        if profile == OutputProfile::WavePcm && plan.audio_edit.is_none() {
            return Err(DomainError::new(
                "INVALID_PLAN",
                "WAVE output requires a reviewed PCM sample edit",
            ));
        }
        let expected_scope = if matches!(
            &rights.source_read.purpose,
            nw_domain::plans::SourcePurpose::RetainedFolderCompanion { .. }
        ) {
            "retained_folder_companion_verified_bytes"
        } else if let Some(settings) = &plan.avc_export {
            avc_export::scope(settings.codec)
        } else if plan.cover_add.is_some() {
            cover_add::scope(profile)
        } else if plan.cover_edit.is_some() {
            cover_edit::scope(profile)
        } else if plan.video_signaling.is_some() {
            video_signaling::SCOPE
        } else if plan.video_sample_aspect_ratio.is_some() {
            video_signaling::sar::SCOPE
        } else if plan.video_retime.is_some() {
            video_retime::SCOPE
        } else if plan.media_join.is_some() {
            media_join::SCOPE
        } else if plan.subtitle_burn.is_some() {
            subtitle_burn::SCOPE
        } else if plan.audio_edit.is_some() {
            audio_edit::scope(Path::new(&plan.output))
        } else if plan.audio_normalization.is_empty() {
            track_append::scope(profile, !plan.added_tracks.is_empty())
        } else {
            audio_normalization::SCOPE
        };
        if plan.verification_scope != expected_scope {
            return Err(DomainError::new(
                "INVALID_PLAN",
                "Review a fresh plan for the current verification contract",
            ));
        }
        if self.ffmpeg != plan.ffmpeg || self.ffprobe != plan.ffprobe {
            return Err(DomainError::new(
                "COMPONENT_CHANGED",
                "Execution engine does not match the reviewed component identities",
            ));
        }
        if plan.resolution.action == CleanAction::Remux {
            profile.admit(&plan.source, &plan.resolution)?;
            if profile == OutputProfile::Matroska {
                admit_matroska(Path::new(&plan.output), &plan.resolution.streams)?;
            }
        }
        track_append::validate_track_additions(plan, profile)?;
        if plan.resolution.action == CleanAction::Remux {
            let expected = if plan.avc_export.is_some() {
                avc_export::invocation(plan, profile)?
            } else if plan.cover_add.is_some() || plan.cover_edit.is_some() {
                cover_add::invocation(plan, profile)?
            } else if plan.video_signaling.is_some() {
                video_signaling::invocation(plan, profile)?
            } else if plan.video_sample_aspect_ratio.is_some() {
                video_signaling::sar::invocation(plan, profile)?
            } else if plan.video_retime.is_some() {
                video_retime::invocation(plan, profile)?
            } else if plan.media_join.is_some() {
                media_join::invocation(plan, profile)?
            } else if plan.audio_edit.is_some() {
                audio_edit::invocation(plan, profile)?
            } else if plan.subtitle_burn.is_some() {
                subtitle_burn::invocation(plan, profile)?
            } else if plan.packet_cut.is_some() {
                packet_cut::invocation(plan, profile)?
            } else if !plan.audio_normalization.is_empty() {
                audio_normalization::invocation(plan, profile)?
            } else {
                let current = lower_with_additions(
                    &plan.source,
                    &plan.resolution,
                    profile,
                    &plan.added_tracks,
                )?;
                if plan.argv_template == current {
                    current
                } else {
                    lower_legacy_remux(&plan.source, &plan.resolution, profile, &plan.added_tracks)?
                }
            };
            if plan.argv_template != expected {
                return Err(DomainError::new(
                    "INVALID_PLAN",
                    "Review a fresh plan for the admitted held-file remux route",
                ));
            }
        }
        if plan.resolution.action != CleanAction::Remux && !plan.argv_template.is_empty() {
            return Err(DomainError::new(
                "INVALID_PLAN",
                "Copy/skip plans cannot contain a media subprocess",
            ));
        }
        if plan.resolution.action != CleanAction::Remux
            && (plan.resolution.metadata_patch.is_some()
                || plan.resolution.chapter_import.is_some())
        {
            return Err(DomainError::new(
                "INVALID_PLAN",
                "Metadata changes require a reviewed remux",
            ));
        }
        Ok(())
    }
}
