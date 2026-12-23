//! Resolve a fresh timeline point to an observed frame of its authorized original source.
use super::*;
use nw_domain::{
    media::asset_relative_source_time,
    projects::frame_match::{COMMAND, Input, Match},
    time::Rational,
};

impl Service {
    pub(in crate::runtime) fn project_match_frame(
        &self,
        context: &Context,
        request: &Request,
        selection: Input,
        cancel: &CancellationToken,
    ) -> Result<Match> {
        let project = request
            .project
            .as_ref()
            .ok_or_else(|| domain::invalid("Match Frame requires a project context"))?;
        let read = self.read_project(context, &project.id, ObjectAction::Read)?;
        check_revision(&read, selection.revision)?;
        let project_id = read.header().id.clone();
        let (binding, at) = selected_source(&read, &selection)?;
        drop(read);
        let SourceBinding::Registered {
            asset_id,
            content_sha256,
            probe_sha256,
            stream_index,
            media_kind: TrackKind::Video,
            ..
        } = binding
        else {
            return Err(unsupported_source());
        };
        let _capacity = self
            .batch_preflights
            .try_acquire()
            .map_err(|_| domain::limit("Match Frame observation capacity is busy"))?;
        let (
            verified,
            HeldSource {
                asset,
                stamp,
                record_hash,
            },
        ) = self.registered_project_source(context, &asset_id, stream_index, cancel)?;
        if !matches!(verified, SourceBinding::Registered {content_sha256: content, probe_sha256: probe, media_kind: TrackKind::Video, ..}
            if content == content_sha256 && probe == probe_sha256)
        {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "The original source differs from the committed clip binding",
            ));
        }
        if asset.probe.is_still_image() {
            return Err(unsupported_source());
        }
        // Retained legacy windows do not distinguish absolute PTS and asset-relative placements.
        if asset_relative_source_time(&asset, stream_index, Rational::ZERO).ok()
            != Some(Rational::ZERO)
        {
            return Err(DomainError::new(
                "FRAME_MATCH_CLOCK_UNSUPPORTED",
                "Match Frame requires a verified common zero source origin",
            ));
        }
        let (frame, stamp) =
            tokio::runtime::Handle::current().block_on(self.engine()?.locate_exact_video_frame(
                &asset,
                stamp,
                stream_index,
                at,
                cancel.clone(),
            ))?;
        let _acceptance = self.mutation.lock().map_err(|_| lock_error())?;
        if self
            .policy(context)?
            .is_some_and(|policy| !policy.allows_command(COMMAND))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "The Match Frame grant changed",
            ));
        }
        let current = self.read_project(context, &project.id, ObjectAction::Read)?;
        check_revision(&current, selection.revision)?;
        self.recheck_matched_source(context, &asset, &stamp, &record_hash)?;
        if cancel.is_cancelled() {
            return Err(DomainError::new("CANCELLED", "Match Frame cancelled"));
        }
        Ok(Match {
            project_id,
            selection,
            asset_id,
            source_sha256: content_sha256,
            stream_index,
            frame,
        })
    }
}

fn selected_source(
    read: &ProjectReadSnapshot,
    selection: &Input,
) -> Result<(SourceBinding, Rational)> {
    let sequence = read.entity(&selection.sequence_id)?;
    sequence.semantics()?;
    let sequence: Sequence = sequence.payload("sequence")?;
    grid_tick(selection.at, sequence.settings.frame_rate)?;
    let entity = read.entity(&selection.clip_id)?;
    entity.semantics()?;
    let clip: Clip = entity.payload("clip")?;
    let point = selection.source_point(&clip)?;
    let track = read.entity(&clip.track_id)?;
    track.semantics()?;
    let metadata: Track = track.payload("track")?;
    if entity.owner_id.as_ref() != Some(&clip.track_id)
        || metadata.sequence_id != selection.sequence_id
        || track.owner_id.as_ref() != Some(&selection.sequence_id)
        || !entity
            .references
            .iter()
            .any(|link| link.role == "source" && link.target == clip.source_id)
    {
        return Err(DomainError::new(
            "PROJECT_CORRUPT",
            "The selected clip ownership or source does not match its timeline",
        ));
    }
    if !entity.enabled || !track.enabled {
        return Err(DomainError::new(
            "FRAME_MATCH_NOT_FOUND",
            "The clip or its track is disabled",
        ));
    }
    if metadata.kind != TrackKind::Video || entity.semantic_scope != "entity" {
        return Err(unsupported_source());
    }
    let source = read.entity(&clip.source_id)?;
    source.semantics()?;
    if !source.enabled || source.semantic_scope != "entity" {
        return Err(unsupported_source());
    }
    Ok((source.payload("source_binding")?, point))
}

fn check_revision(read: &ProjectReadSnapshot, revision: Revision) -> Result<()> {
    if read.header().revision != revision {
        return Err(DomainError::new(
            "STALE_REVISION",
            "The Match Frame project revision changed",
        ));
    }
    Ok(())
}

fn unsupported_source() -> DomainError {
    DomainError::new(
        "FRAME_MATCH_SOURCE_UNSUPPORTED",
        "Choose an enabled registered original video occurrence",
    )
}
