//! Reverse-match one decoded original frame on an explicit picture track.
use super::*;
use nw_domain::{
    media::{MAX_CLIPS, MAX_RAW_BYTES, RenderRead, asset_relative_source_time},
    projects::reverse_match::{COMMAND, Input, Match},
    stream_observations::{Input as ObservationInput, Kind},
    time::Rational,
};

impl Service {
    pub(in crate::runtime) fn project_reverse_match(
        &self,
        context: &Context,
        request: &Request,
        selection: Input,
        cancel: &CancellationToken,
    ) -> Result<Match> {
        selection.validate()?;
        let project = request
            .project
            .as_ref()
            .ok_or_else(|| domain::invalid("Reverse match requires a project context"))?;
        let initial = self.read_project(context, &project.id, ObjectAction::Read)?;
        check_revision(&initial, &selection)?;
        selected_track(&initial, &selection)?;
        drop(initial);
        let _capacity = self
            .batch_preflights
            .try_acquire()
            .map_err(|_| domain::limit("Reverse match source observation capacity is busy"))?;
        let (
            source,
            HeldSource {
                asset,
                stamp,
                record_hash,
            },
        ) = self.registered_project_source(
            context,
            &selection.asset_id,
            selection.stream_index,
            cancel,
        )?;
        let SourceBinding::Registered {
            probe_sha256,
            media_kind: TrackKind::Video,
            ..
        } = source
        else {
            return Err(domain::invalid(
                "Reverse match requires one original physical video stream",
            ));
        };
        if asset.identity.sha256 != selection.source_sha256 {
            return Err(source_changed());
        }
        // Older clip rows cannot distinguish original PTS from relative placement.
        // With a proven zero origin, both clocks use the same exact coordinates.
        if asset_relative_source_time(&asset, selection.stream_index, Rational::ZERO).ok()
            != Some(Rational::ZERO)
        {
            return Err(DomainError::new(
                "FRAME_MATCH_CLOCK_UNSUPPORTED",
                "Reverse match requires the source stream and asset to share a verified zero origin",
            ));
        }
        let observation = ObservationInput {
            asset_id: selection.asset_id.clone(),
            stream_index: selection.stream_index,
            kind: Kind::Frames,
            first: selection.frame_index,
            limit: 1,
        };
        let (observed, stamp) = tokio::runtime::Handle::current().block_on(
            self.engine()?.observe_exact_video_clock(
                &asset,
                stamp,
                observation.clone(),
                cancel.clone(),
            ),
        )?;
        if observed.selection != observation || observed.source_sha256 != selection.source_sha256 {
            return Err(source_changed());
        }
        let pts = observed
            .rows
            .first()
            .filter(|row| row.ordinal == selection.frame_index.to_string())
            .and_then(|row| row.pts)
            .ok_or_else(|| {
                DomainError::new(
                    "FRAME_UNAVAILABLE",
                    "The requested decoded source frame was not observed",
                )
            })?;
        if pts < Rational::ZERO {
            return Err(DomainError::new(
                "FRAME_MATCH_CLOCK_UNSUPPORTED",
                "The decoded source timestamp precedes the admitted zero origin",
            ));
        }
        let read = self.read_project(context, &project.id, ObjectAction::Read)?;
        check_revision(&read, &selection)?;
        let (clip_id, timeline_at) =
            find_occurrence(&read, &selection, &probe_sha256, pts, cancel)?;
        let project_id = read.header().id.clone();
        drop(read);
        let _acceptance = self.mutation.lock().map_err(|_| lock_error())?;
        if self
            .policy(context)?
            .is_some_and(|policy| !policy.allows_command(COMMAND))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "The reverse-match grant changed",
            ));
        }
        let current = self.read_project(context, &project.id, ObjectAction::Read)?;
        check_revision(&current, &selection)?;
        self.object(context, &asset.id, &asset.creator)?;
        let registered = Path::new(&asset.identity.path);
        if self.path(context, registered, false)? != registered
            || self.store.project_fact_hash(&named("asset", &asset.id)?)? != record_hash
        {
            return Err(source_changed());
        }
        stamp.revalidate()?;
        cancelled(cancel)?;
        Ok(Match {
            project_id,
            selection,
            clip_id,
            source_pts: pts,
            timeline_at,
        })
    }
}

fn selected_track(read: &ProjectReadSnapshot, selection: &Input) -> Result<Track> {
    let _: Sequence = read.entity(&selection.sequence_id)?.payload("sequence")?;
    let entity = read.entity(&selection.track_id)?;
    entity.semantics()?;
    let track: Track = entity.payload("track")?;
    if track.sequence_id != selection.sequence_id || track.kind != TrackKind::Video {
        return Err(domain::invalid(
            "Choose a picture track in the captured sequence",
        ));
    }
    if !entity.enabled {
        return Err(no_match());
    }
    Ok(track)
}

fn find_occurrence(
    read: &ProjectReadSnapshot,
    selection: &Input,
    probe_sha256: &str,
    pts: Rational,
    cancel: &CancellationToken,
) -> Result<(EntityId, Rational)> {
    let track = selected_track(read, selection)?;
    let ids = read.direct_source_clip_ids(
        &selection.sequence_id,
        &selection.track_id,
        &track,
        MAX_CLIPS,
    )?;
    let mut remaining = MAX_RAW_BYTES;
    let mut matched = None;
    for id in ids {
        cancelled(cancel)?;
        let entity = capture_entity(read, &id, &mut remaining)?;
        if !entity.enabled {
            continue;
        }
        entity.semantics()?;
        let clip: Clip = entity.payload("clip")?;
        if clip.track_id != selection.track_id || clip.sequence_id != selection.sequence_id {
            return Err(DomainError::new(
                "PROJECT_CORRUPT",
                "Reverse-match clip differs from its selected track",
            ));
        }
        let source = capture_entity(read, &clip.source_id, &mut remaining)?;
        source.semantics()?;
        let SourceBinding::Registered {
            asset_id,
            content_sha256,
            probe_sha256: binding_probe,
            stream_index,
            media_kind: TrackKind::Video,
            ..
        } = source.payload("source_binding")?
        else {
            continue;
        };
        if asset_id != selection.asset_id || stream_index != selection.stream_index {
            continue;
        }
        if content_sha256 != selection.source_sha256 || binding_probe != probe_sha256 {
            return Err(source_changed());
        }
        if pts < clip.source_range.start || pts >= clip.source_range.end {
            continue;
        }
        if clip.rate != Rational::new(1, 1)? || clip.source_range.duration()? != clip.duration {
            return Err(DomainError::new(
                "FRAME_MATCH_CLOCK_UNSUPPORTED",
                "Reverse match supports exact unit-rate occurrences",
            ));
        }
        if matched.is_some() {
            return Err(DomainError::new(
                "FRAME_MATCH_AMBIGUOUS",
                "The source frame occurs more than once on the selected track",
            ));
        }
        let at = clip
            .sequence_start
            .checked_add(pts.checked_sub(clip.source_range.start)?)?;
        matched = Some((id, at));
    }
    let (clip_id, at) = matched.ok_or_else(no_match)?;
    grid_tick(at, track.grid)?;
    Ok((clip_id, at))
}

fn capture_entity(
    read: &ProjectReadSnapshot,
    id: &EntityId,
    remaining: &mut usize,
) -> Result<EntityEnvelope> {
    let raw = read
        .render_raw_entity(id, *remaining)?
        .ok_or_else(DomainError::object_not_found)?;
    *remaining -= raw.len();
    let entity: EntityEnvelope = serde_json::from_str(&raw)
        .map_err(|_| DomainError::new("PROJECT_CORRUPT", "Invalid reverse-match entity"))?;
    if entity.id != *id || entity.project_id != read.header().id {
        return Err(DomainError::new(
            "PROJECT_CORRUPT",
            "Reverse-match entity identity differs",
        ));
    }
    entity.validate()?;
    Ok(entity)
}

fn check_revision(read: &ProjectReadSnapshot, selection: &Input) -> Result<()> {
    if read.header().revision != selection.revision {
        return Err(DomainError::new(
            "STALE_REVISION",
            "The reverse-match project revision changed",
        ));
    }
    Ok(())
}

fn cancelled(cancel: &CancellationToken) -> Result<()> {
    if cancel.is_cancelled() {
        return Err(DomainError::new("CANCELLED", "Reverse match cancelled"));
    }
    Ok(())
}

fn no_match() -> DomainError {
    DomainError::new(
        "FRAME_MATCH_NOT_FOUND",
        "The selected source frame is not used on this picture track",
    )
}

fn source_changed() -> DomainError {
    DomainError::new(
        "SOURCE_CHANGED",
        "The reverse-match source differs from its committed identity",
    )
}
