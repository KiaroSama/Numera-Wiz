//! Prove the nearest cuts that define a registered still's visible cadence.
use super::{
    mixed::{active_video, capture_mixed_frame, capture_mixed_picture_window},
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
    let mut frame = capture_mixed_frame(read, sequence_id, revision, at)?;
    let mut evidence = BoundaryEvidence::default();
    let mut inert = BTreeSet::new();
    let mut occurrence = None;
    for clip in active_video(&frame, at) {
        if !evidence.inert_occurrence(read, &frame, clip)? {
            occurrence = Some(clip);
            break;
        }
        inert.insert(clip.id.clone());
    }
    let Some(occurrence) =
        occurrence.filter(|clip| matches!(&clip.source, OccurrenceSource::Registered { .. }))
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
    let selected_order = selected_track.order;
    let occurrence_id = occurrence.occurrence_id.clone();
    for track in &mut frame.tracks {
        track.clips.retain(|clip| !inert.contains(&clip.id));
    }
    let mut span = TimeRange {
        start: clip.sequence_start,
        end: clip.end()?,
    };

    // A registered top layer is opaque. The nearest higher contributing clips
    // delimit its visible run, independent of cuts on tracks underneath it.
    for track in frame
        .tracks
        .iter()
        .rev()
        .filter(|track| track.kind == TrackKind::Video && track.order > selected_order)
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
            if let Some(point) = evidence.nearest(read, &boundary, frame.composition.is_some())? {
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
    let mut picture = capture_mixed_picture_window(read, sequence_id, revision, span)?;
    inert.clear();
    for track in picture
        .tracks
        .iter()
        .filter(|track| track.order > selected_order)
    {
        for clip in &track.clips {
            if evidence.inert_occurrence(read, &picture, clip)? {
                inert.insert(clip.id.clone());
            }
        }
    }
    for track in &mut picture.tracks {
        track.clips.retain(|clip| !inert.contains(&clip.id));
    }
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
            .is_none_or(|window| window.occurrence_id != occurrence_id)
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
        boundary_facts: evidence
            .facts
            .into_values()
            .chain(evidence.sources.into_values().map(|source| source.fact))
            .collect(),
    })
}

struct BoundarySource {
    fact: RawFact,
    inert_duration: Option<Rational>,
}

#[derive(Default)]
struct BoundaryEvidence {
    bytes: usize,
    facts: BTreeMap<EntityId, RawFact>,
    sources: BTreeMap<EntityId, BoundarySource>,
}

impl BoundaryEvidence {
    fn source(&mut self, read: &impl RenderRead, id: &EntityId) -> Result<&BoundarySource> {
        use std::collections::btree_map::Entry;
        let source = match self.sources.entry(id.clone()) {
            Entry::Occupied(existing) => existing.into_mut(),
            Entry::Vacant(new) => {
                let remaining = MAX_RAW_BYTES - self.bytes;
                let raw = read
                    .render_raw_entity(id, remaining)?
                    .ok_or_else(DomainError::object_not_found)?;
                if raw.len() > remaining {
                    return Err(projects::limit(
                        "Still boundary observations exceed their budget",
                    ));
                }
                self.bytes += raw.len();
                strict_references(&raw)?;
                let entity: EntityEnvelope = serde_json::from_str(&raw)
                    .map_err(|_| corrupt("Invalid still boundary source envelope"))?;
                let header = read.header();
                if entity.id != *id
                    || entity.project_id != header.id
                    || entity.owner_id.as_ref() != Some(&header.root_bin_id)
                {
                    return Err(corrupt("Still boundary source identity or owner differs"));
                }
                entity.validate()?;
                entity.semantics()?;
                if !entity.enabled || entity.semantic_scope != "entity" {
                    return Err(unsupported(
                        "Still boundary requires an enabled entity-scoped source",
                    ));
                }
                closed(&entity, true)?;
                let inert_duration = match entity.payload::<SourceBinding>("source_binding")? {
                    SourceBinding::SolidColor { rgba, duration }
                        if rgba[3] == 0.0
                            && rgba.iter().all(|value| (0.0..=1.0).contains(value))
                            && duration > Rational::ZERO =>
                    {
                        Some(duration)
                    }
                    _ => None,
                };
                new.insert(BoundarySource {
                    fact: RawFact {
                        id: id.clone(),
                        sha256: projects::hash(raw.as_bytes()),
                        bytes: raw.len(),
                    },
                    inert_duration,
                })
            }
        };
        Ok(source)
    }

    fn inert_occurrence(
        &mut self,
        read: &impl RenderRead,
        capture: &MixedCapture,
        clip: &CapturedOccurrence,
    ) -> Result<bool> {
        if capture.composition.is_none()
            || clip.straight_alpha != Some(0)
            || clip.solid_rgb().is_none()
            || !clip.picture_effects.is_empty()
        {
            return Ok(false);
        }
        // A nonzero authored alpha can also round to zero in the RGB8 projection.
        let source = self.source(read, &clip.source_id)?;
        let admitted = capture.facts.iter().any(|fact| {
            fact.id == source.fact.id
                && fact.sha256 == source.fact.sha256
                && fact.bytes == source.fact.bytes
        });
        if !admitted {
            return Err(corrupt(
                "Still boundary source differs from its captured fact",
            ));
        }
        Ok(source.inert_duration.is_some())
    }

    fn nearest(
        &mut self,
        read: &impl StillBoundaryRead,
        boundary: &StillBoundary<'_>,
        straight_alpha: bool,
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
                    id: entity.id.clone(),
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
                if straight_alpha
                    && entity.clip_effects()?.is_empty()
                    && let Some(duration) = self.source(read, &clip.source_id)?.inert_duration
                {
                    if clip.rate <= Rational::ZERO
                        || clip.source_range.start < Rational::ZERO
                        || clip.source_range.end > duration
                        || clip.source_range.duration()? != clip.duration.checked_mul(clip.rate)?
                    {
                        return Err(corrupt(
                            "Transparent still boundary source geometry differs",
                        ));
                    }
                    for point in [clip.sequence_start, clip.end()?] {
                        projects::grid_tick(point, boundary.grid)?;
                    }
                    return Ok(false);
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
