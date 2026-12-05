//! Prove the nearest cuts that define a registered still's visible cadence.
use super::{
    mixed::{capture_mixed_frame, capture_mixed_picture_window, visible_occurrence},
    *,
};
use projects::views::ClipSummary;

#[derive(Serialize)]
pub struct StillCapture {
    pub frame: MixedCapture,
    pub picture: MixedCapture,
    pub output_frame: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    boundary_facts: Vec<RawFact>,
}

pub fn capture_still_with_cadence<R: StillBoundaryRead>(
    read: &R,
    sequence_id: &EntityId,
    revision: Revision,
    at: Rational,
) -> Result<StillCapture> {
    let frame = capture_mixed_frame(read, sequence_id, revision, at)?;
    let Some(occurrence) = visible_occurrence(&frame, at)
        .filter(|clip| matches!(&clip.source, OccurrenceSource::Registered { .. }))
    else {
        return Ok(StillCapture {
            picture: frame.clone(),
            frame,
            output_frame: 0,
            boundary_facts: Vec::new(),
        });
    };
    let raw = read
        .render_raw_entity(&occurrence.id, MAX_RAW_BYTES)?
        .ok_or_else(DomainError::object_not_found)?;
    let original: EntityEnvelope = serde_json::from_str(&raw)
        .map_err(|_| corrupt("Still cadence clip envelope is invalid"))?;
    let clip: Clip = original.payload("clip")?;
    let selected_track = frame
        .tracks
        .iter()
        .find(|track| track.id == clip.track_id)
        .ok_or_else(|| corrupt("Still cadence clip lost its captured track"))?;
    let mut span = TimeRange {
        start: clip.sequence_start,
        end: clip.end()?,
    };
    let mut evidence = BoundaryEvidence::default();

    // A registered top layer is opaque. The nearest higher contributing clips
    // delimit its visible run, independent of cuts on tracks underneath it.
    for track in frame
        .tracks
        .iter()
        .rev()
        .filter(|track| track.kind == TrackKind::Video && track.order > selected_track.order)
    {
        for direction in [
            StillBoundaryDirection::Before,
            StillBoundaryDirection::After,
        ] {
            let range = match direction {
                StillBoundaryDirection::Before => TimeRange {
                    start: span.start,
                    end: frame.range.start,
                },
                StillBoundaryDirection::After => TimeRange {
                    start: frame.range.end,
                    end: span.end,
                },
            };
            if range.start == range.end {
                continue;
            }
            let boundary = StillBoundary {
                sequence: sequence_id,
                track: &track.id,
                grid: frame.settings.frame_rate,
                range,
                direction,
            };
            if let Some(point) = evidence.nearest(read, &boundary)? {
                match direction {
                    StillBoundaryDirection::Before => span.start = point,
                    StillBoundaryDirection::After => span.end = point,
                }
            }
        }
    }
    if span.end.checked_sub(span.start)?
        > Rational::new(
            i64::from(crate::media_execution::MEDIA_RENDER_TIMEOUT_SECONDS),
            1,
        )?
    {
        return Err(DomainError::new(
            "STILL_CADENCE_CONTEXT_EXCEEDS_PROFILE",
            "The visible registered picture exceeds the 600-second still cadence context",
        ));
    }
    let picture = capture_mixed_picture_window(read, sequence_id, revision, span)?;
    let spans = crate::media::compile_mixed_picture(&picture)?;
    let [visible] = spans.as_slice() else {
        return Err(corrupt(
            "Still cadence range contains more than one visible run",
        ));
    };
    if visible.foreground.is_some()
        || visible
            .window
            .as_ref()
            .is_none_or(|window| window.occurrence_id != occurrence.occurrence_id)
    {
        return Err(corrupt(
            "Still cadence selected a different visible occurrence",
        ));
    }
    let output_frame = projects::grid_tick(at.checked_sub(span.start)?, frame.settings.frame_rate)?;
    Ok(StillCapture {
        frame,
        picture,
        output_frame,
        boundary_facts: evidence.facts.into_values().collect(),
    })
}

#[derive(Default)]
struct BoundaryEvidence {
    bytes: usize,
    facts: BTreeMap<EntityId, RawFact>,
}

impl BoundaryEvidence {
    fn nearest(
        &mut self,
        read: &impl StillBoundaryRead,
        boundary: &StillBoundary<'_>,
    ) -> Result<Option<Rational>> {
        let mut found = None;
        read.visit_still_boundary(
            boundary,
            MAX_RAW_BYTES.saturating_sub(self.bytes),
            &mut |summary: &ClipSummary, raw: &str| {
                if self.facts.len() == MAX_CLIPS || raw.len() > MAX_RAW_BYTES - self.bytes {
                    return Err(projects::limit(
                        "Still boundary observations exceed their budget",
                    ));
                }
                self.bytes += raw.len();
                strict_references(raw)?;
                let entity: EntityEnvelope = serde_json::from_str(raw)
                    .map_err(|_| corrupt("Invalid still boundary clip envelope"))?;
                if entity.id != summary.id
                    || entity.project_id != read.header().id
                    || entity.owner_id.as_ref() != Some(boundary.track)
                {
                    return Err(corrupt(
                        "Still boundary index differs from its clip envelope",
                    ));
                }
                entity.validate()?;
                entity.semantics()?;
                closed(&entity, true)?;
                let clip: Clip = entity.payload("clip")?;
                if &clip.sequence_id != boundary.sequence
                    || &clip.track_id != boundary.track
                    || clip.sequence_start != summary.sequence_start
                    || clip.duration != summary.duration
                    || clip.source_id != summary.source_id
                {
                    return Err(corrupt(
                        "Still boundary index differs from its clip geometry",
                    ));
                }
                let fact = RawFact {
                    id: entity.id,
                    sha256: projects::hash(raw.as_bytes()),
                    bytes: raw.len(),
                };
                if self.facts.insert(fact.id.clone(), fact).is_some() {
                    return Err(corrupt("Still boundary index repeats a clip"));
                }
                if !entity.enabled || entity.semantic_scope == "annotation" {
                    return Ok(false);
                }
                if entity.semantic_scope != "entity" {
                    return Err(unsupported("Still boundary requires an entity-scoped clip"));
                }
                let point = match boundary.direction {
                    StillBoundaryDirection::Before => clip.end()?,
                    StillBoundaryDirection::After => clip.sequence_start,
                };
                projects::grid_tick(point, boundary.grid)?;
                if point < boundary.range.start || point > boundary.range.end {
                    return Err(corrupt("Still boundary crosses the requested frame"));
                }
                found = Some(point);
                Ok(true)
            },
        )?;
        Ok(found)
    }
}
