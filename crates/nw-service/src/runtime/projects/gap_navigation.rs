//! Read exact authored occupancy from a held project and recheck its authority.
use super::*;
use nw_domain::{
    media::{MAX_CLIPS, MAX_RAW_BYTES, MAX_TRACKS, RenderRead},
    projects::gap_navigation::{COMMAND, Input, Neighbor, nearest_gap},
    time::TimeRange,
};

impl Service {
    pub(in crate::runtime) fn navigate_project_gap(
        &self,
        context: &Context,
        request: &Request,
        selection: Input,
        cancel: &CancellationToken,
    ) -> Result<Neighbor> {
        selection.validate()?;
        let project = request
            .project
            .as_ref()
            .ok_or_else(|| domain::invalid("Gap navigation requires a project context"))?;
        let _capacity = self
            .batch_preflights
            .try_acquire()
            .map_err(|_| domain::limit("Gap navigation capacity is busy"))?;
        let read = self.read_project(context, &project.id, ObjectAction::Read)?;
        check_revision(&read, selection.revision)?;
        let mut spans = collect_spans(&read, &selection, cancel)?;
        let gap = nearest_gap(&mut spans, selection.at, selection.direction)?;
        let project_id = read.header().id.clone();
        drop(read);

        let _acceptance = self.mutation.lock().map_err(|_| lock_error())?;
        if self
            .policy(context)?
            .is_some_and(|profile| !profile.allows_command(COMMAND))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Current authority does not allow gap navigation",
            ));
        }
        let current = self.read_project(context, &project.id, ObjectAction::Read)?;
        check_revision(&current, selection.revision)?;
        cancelled(cancel)?;
        Ok(Neighbor {
            project_id,
            selection,
            gap,
        })
    }
}

fn collect_spans(
    read: &ProjectReadSnapshot,
    selection: &Input,
    cancel: &CancellationToken,
) -> Result<Vec<TimeRange>> {
    cancelled(cancel)?;
    let mut remaining = MAX_RAW_BYTES;
    let sequence: Sequence =
        capture_entity(read, &selection.sequence_id, &mut remaining)?.payload("sequence")?;
    let tracks = match &selection.track_id {
        Some(track) => vec![track.clone()],
        None => {
            read.track_ids_for_render(&selection.sequence_id, sequence.track_count, MAX_TRACKS)?
        }
    };
    let mut spans = Vec::new();
    for track_id in tracks {
        cancelled(cancel)?;
        let track: Track = capture_entity(read, &track_id, &mut remaining)?.payload("track")?;
        if track.sequence_id != selection.sequence_id {
            return Err(domain::invalid(
                "Gap search track is outside the selected sequence",
            ));
        }
        let ids = read.direct_source_clip_ids(
            &selection.sequence_id,
            &track_id,
            &track,
            MAX_CLIPS - spans.len(),
        )?;
        for id in ids {
            cancelled(cancel)?;
            let entity = capture_entity(read, &id, &mut remaining)?;
            entity.semantics()?;
            let clip: Clip = entity.payload("clip")?;
            if clip.sequence_id != selection.sequence_id || clip.track_id != track_id {
                return Err(corrupt(
                    "Gap navigation clip differs from its indexed track",
                ));
            }
            let span = TimeRange {
                start: clip.sequence_start,
                end: clip.end()?,
            };
            span.validate()?;
            domain::grid_tick(span.start, track.grid)?;
            domain::grid_tick(span.end, track.grid)?;
            spans.push(span);
        }
    }
    Ok(spans)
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
    let entity: EntityEnvelope =
        serde_json::from_str(&raw).map_err(|_| corrupt("Invalid gap navigation entity"))?;
    if entity.id != *id || entity.project_id != read.header().id {
        return Err(corrupt("Gap navigation entity identity differs"));
    }
    entity.validate()?;
    Ok(entity)
}

fn check_revision(read: &ProjectReadSnapshot, revision: Revision) -> Result<()> {
    if read.header().revision != revision {
        return Err(DomainError::new(
            "STALE_REVISION",
            "The gap navigation project revision changed",
        ));
    }
    Ok(())
}

fn cancelled(cancel: &CancellationToken) -> Result<()> {
    if cancel.is_cancelled() {
        return Err(DomainError::new("CANCELLED", "Gap navigation cancelled"));
    }
    Ok(())
}

fn corrupt(message: &'static str) -> DomainError {
    DomainError::new("PROJECT_CORRUPT", message)
}
