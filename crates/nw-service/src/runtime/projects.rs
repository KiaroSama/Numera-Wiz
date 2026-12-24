//! Authoritative project edits share current policy, replay-first acceptance and the receipt kernel.
const LOG_TARGET: &str = module_path!();
use super::*;
use nw_domain::projects::{
    self as domain,
    edit::{
        AllocatedIds, ProjectEditIntent, ProjectRead, check_compatibility, resolve_edit,
        validate_patch_clips,
    },
    *,
};
use nw_store::projects::{HistoryAction, ProjectCommit, ProjectReadSnapshot};
use std::collections::{BTreeMap, VecDeque};
mod dispatch;
mod frame_match;
mod gap_navigation;
mod import_place;
mod marker_csv;
mod package_plan;
mod project_asset_log;
mod project_captions;
mod project_notes;
mod relink;
mod reverse_match;
mod scene_apply;
mod source_availability;
mod source_timecode;
mod source_windows;
use source_windows::{
    record_placement_clock, source_window_checks, validate_asset_relative_place_window,
    validate_declared_source_extent,
};

pub(super) struct HeldSource {
    pub(super) asset: Asset,
    pub(super) stamp: files::SourceStamp,
    pub(super) record_hash: String,
}
impl Service {
    pub(super) fn read_project(
        &self,
        context: &Context,
        id: &str,
        action: ObjectAction,
    ) -> Result<ProjectReadSnapshot> {
        validate_id(id)?;
        let creator = self.store.project_creator(id)?;
        self.object_action(context, ObjectKind::Project, id, &creator, action)?;
        let read = self.store.project_read(id)?;
        self.object_action(
            context,
            ObjectKind::Project,
            id,
            &read.header().creator,
            action,
        )?;
        Ok(read)
    }
    pub(super) fn project_receipt_readable(
        &self,
        context: &Context,
        response: &Response,
    ) -> Result<bool> {
        let id = response
            .result
            .as_ref()
            .and_then(|v| v["project_id"].as_str())
            .ok_or_else(|| DomainError::new("STORAGE_ERROR", "Project receipt identity missing"))?;
        match self.read_project(context, id, ObjectAction::Read) {
            Ok(_) => Ok(true),
            Err(error) if error.code == "OBJECT_NOT_FOUND" => Ok(false),
            Err(error) => Err(error),
        }
    }
    pub(super) fn registered_project_source(
        &self,
        context: &Context,
        asset_id: &str,
        index: u32,
        cancel: &CancellationToken,
    ) -> Result<(SourceBinding, HeldSource)> {
        let key = named("asset", asset_id)?;
        let (asset, record_hash) = self
            .store
            .registered_asset_record(&key)?
            .ok_or_else(DomainError::object_not_found)?;
        self.object(context, &asset.id, &asset.creator)?;
        let path = self.path(context, Path::new(&asset.identity.path), false)?;
        if path != Path::new(&asset.identity.path) {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "Registered source path no longer resolves to its frozen identity",
            ));
        }
        let source = registered_binding(&asset, index)?;
        let stamp = files::SourceStamp::capture_resolved(&path)?;
        if let Some(object) = &asset.source_object {
            stamp.require_object(object)?;
        }
        let expected_bytes = asset
            .identity
            .bytes
            .parse::<u64>()
            .map_err(|_| domain::invalid("Registered source size is invalid"))?;
        if expected_bytes.to_string() != asset.identity.bytes {
            return Err(domain::invalid("Registered source size is not canonical"));
        }
        #[cfg(test)]
        self.preflight_started();
        let identity = stamp.identity_with_limit(cancel, expected_bytes)?;
        if identity != asset.identity {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "Held registered source bytes differ",
            ));
        }
        stamp.revalidate()?;
        Ok((
            source,
            HeldSource {
                asset,
                stamp,
                record_hash,
            },
        ))
    }

    fn recheck_matched_source(
        &self,
        context: &Context,
        asset: &Asset,
        stamp: &files::SourceStamp,
        record_hash: &str,
    ) -> Result<()> {
        self.object(context, &asset.id, &asset.creator)?;
        let registered = Path::new(&asset.identity.path);
        if self.path(context, registered, false)? != registered
            || self.store.project_fact_hash(&named("asset", &asset.id)?)? != record_hash
        {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "The matched source differs from its committed identity",
            ));
        }
        stamp.revalidate()
    }

    pub(super) fn export_binary_track(
        &self,
        context: &Context,
        command: &str,
        format: binary_interchange::Format,
        capture: &nw_domain::media::MixedCapture,
        track_id: &EntityId,
        cancel: &CancellationToken,
    ) -> Result<nw_domain::interchange::BinaryTrackExport> {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        use nw_domain::{
            interchange::{BinaryTrackExport, MAX_BINARY_BYTES},
            media::OccurrenceSource,
        };

        let track = capture
            .tracks
            .iter()
            .find(|track| track.id == *track_id)
            .ok_or_else(|| domain::invalid("Select one enabled track for binary interchange"))?;
        let _permit = self
            .batch_preflights
            .try_acquire()
            .map_err(|_| domain::limit("Source preflight capacity is busy; retry this request"))?;
        let stale_source =
            || DomainError::new("SOURCE_CHANGED", "Binary interchange source changed");
        let mut assets = BTreeMap::new();
        let mut sources = BTreeMap::new();
        for clip in &track.clips {
            let OccurrenceSource::Registered {
                asset_id,
                stream_index,
                content_sha256,
                probe_sha256,
                media_kind,
                ..
            } = &clip.source
            else {
                return Err(domain::invalid(
                    "Binary interchange requires registered media",
                ));
            };
            let (binding, held) = match sources.entry((asset_id, *stream_index)) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    let source =
                        self.registered_project_source(context, asset_id, *stream_index, cancel)?;
                    entry.insert(source)
                }
            };
            if !matches!(&*binding, SourceBinding::Registered {
                content_sha256: actual_content,
                probe_sha256: actual_probe,
                media_kind: actual_kind,
                ..
            } if actual_content == content_sha256 && actual_probe == probe_sha256 && actual_kind == media_kind)
            {
                return Err(stale_source());
            }
            assets
                .entry(asset_id.clone())
                .or_insert_with(|| held.asset.clone());
        }
        let output = binary_interchange::export(format, capture, track_id, &assets)?;
        if output.document.len() > MAX_BINARY_BYTES {
            return Err(domain::limit("Binary interchange document exceeds 160 KiB"));
        }

        let _guard = self.mutation.lock().map_err(|_| lock_error())?;
        if cancel.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "Binary interchange export cancelled",
            ));
        }
        if self
            .policy(context)?
            .as_ref()
            .is_some_and(|policy| !policy.allows_command(command))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Binary interchange grant changed",
            ));
        }
        let current =
            self.read_project(context, capture.project_id.as_str(), ObjectAction::Read)?;
        if current.header().revision != capture.project_revision {
            return Err(DomainError::new(
                "STALE_REVISION",
                "Binary interchange project revision changed",
            ));
        }
        for (_, held) in sources.into_values() {
            self.object(context, &held.asset.id, &held.asset.creator)?;
            let path = Path::new(&held.asset.identity.path);
            if self.path(context, path, false)? != path {
                return Err(stale_source());
            }
            held.stamp.revalidate()?;
        }
        Ok(BinaryTrackExport {
            project_id: capture.project_id.clone(),
            sequence_id: capture.sequence_id.clone(),
            track_id: track_id.clone(),
            revision: capture.project_revision,
            range: capture.range,
            document_base64: STANDARD.encode(output.document),
            document_sha256: output.document_sha256,
            sources: output.sources,
        })
    }

    pub(super) fn wave_marker_projection(
        &self,
        context: &Context,
        request: &Request,
        input: wave_projection::Input,
        cancel: &CancellationToken,
    ) -> Result<Response> {
        let project = &request
            .project
            .as_ref()
            .ok_or_else(|| domain::invalid("Wave cue projection requires a project context"))?
            .id;
        let read = self.read_project(context, project, ObjectAction::Read)?;
        let stale = || DomainError::new("STALE_REVISION", "Wave cue projection revision changed");
        if read.header().revision != input.revision {
            return Err(stale());
        }
        let project_id = read.header().id.clone();
        let clip: Clip = read.entity(&input.clip_id)?.payload("clip")?;
        let SourceBinding::Registered {
            asset_id,
            content_sha256,
            probe_sha256,
            stream_index,
            media_kind: TrackKind::Audio,
            ..
        } = read.entity(&clip.source_id)?.payload("source_binding")?
        else {
            return Err(domain::invalid("Choose a registered WAVE audio occurrence"));
        };
        drop(read);
        let _permit = self
            .batch_preflights
            .try_acquire()
            .map_err(|_| domain::limit("Source preflight capacity is busy; retry this request"))?;
        let (binding, held) =
            self.registered_project_source(context, &asset_id, stream_index, cancel)?;
        if !matches!(
            binding,
            SourceBinding::Registered {
                content_sha256: actual_content,
                probe_sha256: actual_probe,
                media_kind: TrackKind::Audio,
                ..
            } if actual_content == content_sha256 && actual_probe == probe_sha256
        ) {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "WAVE occurrence source changed",
            ));
        }
        let wave = nw_engine::inspect_wave_cues(&held.asset, &held.stamp, cancel)?;
        let cues = wave_projection::map_cues(&clip, &wave)?;

        let _guard = self.mutation.lock().map_err(|_| lock_error())?;
        if cancel.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "Wave cue projection cancelled",
            ));
        }
        if self
            .policy(context)?
            .as_ref()
            .is_some_and(|policy| !policy.allows_command(&request.command.id))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Wave cue projection grant changed",
            ));
        }
        if self
            .read_project(context, project, ObjectAction::Read)?
            .header()
            .revision
            != input.revision
        {
            return Err(stale());
        }
        self.object(context, &held.asset.id, &held.asset.creator)?;
        let path = Path::new(&held.asset.identity.path);
        if self.path(context, path, false)? != path
            || self
                .store
                .project_fact_hash(&named("asset", &held.asset.id)?)?
                != held.record_hash
        {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "Registered WAVE authority changed",
            ));
        }
        held.stamp.revalidate()?;
        let result = wave_projection::Projection {
            project_id,
            sequence_id: clip.sequence_id,
            clip_id: input.clip_id,
            occurrence_id: clip.occurrence_id,
            revision: input.revision,
            asset_id: wave.asset_id,
            source_sha256: wave.source_sha256,
            sample_rate_hz: wave.sample_rate_hz,
            cues,
        };
        Ok(Response::success(&request.request_id, value(&result)?).bounded())
    }
    pub(super) fn project_through_edits(
        &self,
        context: &Context,
        request: &Request,
        input: through_edits::Input,
        cancel: &CancellationToken,
    ) -> Result<Response> {
        let project = request
            .project
            .as_ref()
            .ok_or_else(|| domain::invalid("Through-edit search requires a project context"))?;
        let _permit = self.batch_preflights.try_acquire().map_err(|_| {
            domain::limit("Through-edit search capacity is busy; retry this request")
        })?;
        let read = self.read_project(context, &project.id, ObjectAction::Read)?;
        let matches = through_edits::list(&read, input, || {
            if cancel.is_cancelled() {
                Err(DomainError::new(
                    "CANCELLED",
                    "Through-edit search cancelled",
                ))
            } else {
                Ok(())
            }
        })?;
        drop(read);
        let _guard = self.mutation.lock().map_err(|_| lock_error())?;
        if self
            .policy(context)?
            .is_some_and(|profile| !profile.allows_command(through_edits::COMMAND))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Current authority does not allow through-edit search",
            ));
        }
        let current = self.read_project(context, &project.id, ObjectAction::Read)?;
        if current.header().revision != matches.selection.revision {
            return Err(DomainError::new(
                "STALE_REVISION",
                "Project changed during through-edit search",
            ));
        }
        if cancel.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "Through-edit search cancelled",
            ));
        }
        Ok(Response::success(&request.request_id, value(&matches)?))
    }
}

fn registered_binding(asset: &Asset, index: u32) -> Result<SourceBinding> {
    let stream = asset
        .probe
        .streams
        .iter()
        .find(|s| s.index == index)
        .ok_or_else(|| domain::invalid("Physical source stream index is absent"))?;
    let kind = match stream.kind {
        nw_domain::mux::StreamKind::Video if !stream.attached_picture() => TrackKind::Video,
        nw_domain::mux::StreamKind::Audio => TrackKind::Audio,
        _ => {
            return Err(domain::invalid(
                "Project placement requires a physical video/audio stream",
            ));
        }
    };
    Ok(SourceBinding::Registered {
        asset_id: asset.id.clone(),
        content_sha256: asset.identity.sha256.clone(),
        probe_sha256: domain::hash(
            &serde_json::to_vec(&asset.probe).map_err(|e| domain::invalid(e.to_string()))?,
        ),
        stream_index: index,
        media_kind: kind,
        extent_verification: "pending".into(),
        scene_range: None,
        source_clock: None,
    })
}

#[cfg(test)]
#[path = "projects/tests.rs"]
pub(super) mod tests;

#[cfg(test)]
#[path = "projects/regression_tests.rs"]
pub(super) mod regression_tests;

#[cfg(test)]
#[path = "projects/projects_coverage_tests.rs"]
mod projects_coverage_tests;
