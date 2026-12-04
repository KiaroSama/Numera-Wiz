//! Capture authoritative mixed sequence inputs before any media is opened.
use super::*;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MixedCapture {
    pub project_id: ProjectId,
    pub project_revision: Revision,
    pub sequence_id: EntityId,
    pub range: TimeRange,
    pub settings: MediaSettings,
    pub header_sha256: String,
    pub header_bytes: usize,
    pub facts: Vec<RawFact>,
    pub tracks: Vec<CapturedTrack>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub composition: Option<projects::CompositionPolicy>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CapturedTrack {
    pub id: EntityId,
    pub kind: TrackKind,
    pub order: u32,
    #[serde(default, skip_serializing_if = "projects::is_unity_gain")]
    pub gain_centidb: i16,
    pub clips: Vec<CapturedOccurrence>,
}

impl CapturedTrack {
    pub fn has_clip_gain(&self) -> bool {
        self.clips.iter().any(|clip| clip.gain_centidb != 0)
    }

    pub fn has_picture_effects(&self) -> bool {
        self.clips
            .iter()
            .any(|clip| !clip.picture_effects.is_empty())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CapturedOccurrence {
    pub id: EntityId,
    pub occurrence_id: EntityId,
    pub source_id: EntityId,
    pub sequence_range: TimeRange,
    pub source_range: TimeRange,
    pub rate: Rational,
    pub source: OccurrenceSource,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub picture_effects: Vec<projects::effects::ClipEffect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub straight_alpha: Option<u8>,
    #[serde(default, skip_serializing_if = "projects::is_unity_gain")]
    pub gain_centidb: i16,
}

impl CapturedOccurrence {
    /// Map a compiled relative point back to the clock used by stored effect keys.
    pub fn editor_source_time(&self, relative: Rational) -> Result<Rational> {
        if let OccurrenceSource::Registered {
            source_clock: Some(clock),
            ..
        } = &self.source
            && clock.axis == projects::source_clock::Axis::OriginalPts
        {
            return clock.asset_origin.checked_add(relative);
        }
        Ok(relative)
    }

    pub fn solid_rgb(&self) -> Option<[u8; 3]> {
        match &self.source {
            OccurrenceSource::SolidColor { rgb } => Some(*rgb),
            OccurrenceSource::Registered { .. } => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum OccurrenceSource {
    SolidColor {
        rgb: [u8; 3],
    },
    Registered {
        asset_id: String,
        content_sha256: String,
        probe_sha256: String,
        stream_index: u32,
        media_kind: TrackKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source_clock: Option<projects::source_clock::RegisteredClock>,
    },
}

pub fn visible_occurrence(capture: &MixedCapture, at: Rational) -> Option<&CapturedOccurrence> {
    active_video(capture, at).next()
}

pub(in crate::media) fn active_video(
    capture: &MixedCapture,
    at: Rational,
) -> impl Iterator<Item = &CapturedOccurrence> {
    capture
        .tracks
        .iter()
        .rev()
        .filter(|track| track.kind == TrackKind::Video)
        .filter_map(move |track| {
            track
                .clips
                .iter()
                .find(|clip| clip.sequence_range.contains(at))
        })
}

#[derive(Clone, Copy)]
struct CaptureWindow {
    range: TimeRange,
    composition: Option<projects::CompositionPolicy>,
}

fn occurrence<R: RenderRead>(
    closure: &Closure<'_, R>,
    root: &EntityId,
    track_id: &EntityId,
    track: &Track,
    id: &EntityId,
    window: CaptureWindow,
    occurrences: &mut BTreeSet<EntityId>,
) -> Result<Option<CapturedOccurrence>> {
    let CaptureWindow { range, composition } = window;
    let entity = closure.entity(id)?;
    let clip: Clip = entity.payload("clip")?;
    if clip.sequence_id != track.sequence_id
        || clip.track_id != *track_id
        || entity.owner_id.as_ref() != Some(track_id)
        || !occurrences.insert(clip.occurrence_id.clone())
    {
        return Err(corrupt("Compiler clip interval identity/ownership differs"));
    }
    if clip.duration <= Rational::ZERO
        || clip.rate <= Rational::ZERO
        || clip.source_range.duration()? != clip.duration.checked_mul(clip.rate)?
    {
        return Err(corrupt("Compiler clip source extent/rate map differs"));
    }
    let end = clip.end()?;
    if end <= range.start || clip.sequence_start >= range.end {
        return Err(corrupt(
            "Compiler interval index returned a nonintersecting clip",
        ));
    }
    for point in [clip.sequence_start, end] {
        projects::grid_tick(point, track.grid)?;
    }
    let source = closure.entity(&clip.source_id)?;
    if source.owner_id.as_ref() != Some(root)
        || !entity
            .references
            .iter()
            .any(|r| r.role == "source" && r.target == clip.source_id)
    {
        return Err(corrupt("Compiler source ownership/reference differs"));
    }
    if !entity.enabled || entity.semantic_scope == "annotation" {
        return Ok(None);
    }
    if entity.semantic_scope != "entity" || source.semantic_scope != "entity" || !source.enabled {
        return Err(unsupported(
            "Enabled clip requires an enabled entity-scoped source",
        ));
    }
    let (source, straight_alpha, source_start) =
        match source.payload::<SourceBinding>("source_binding")? {
            SourceBinding::SolidColor { rgba, duration } => {
                if track.kind != TrackKind::Video
                    || duration <= Rational::ZERO
                    || clip.source_range.start < Rational::ZERO
                    || clip.source_range.end > duration
                {
                    return Err(corrupt("Color source requires a finite video occurrence"));
                }
                let [red, green, blue, alpha] = rgba;
                if (alpha != 1.0 && composition.is_none())
                    || rgba.iter().any(|value| !(0.0..=1.0).contains(value))
                {
                    return Err(DomainError::new(
                        "UNSUPPORTED_COLOR_PRECISION",
                        if composition.is_some() {
                            "Straight-alpha composition requires normalized sRGB colors"
                        } else {
                            "Mixed media requires opaque normalized sRGB colors"
                        },
                    ));
                }
                let alpha = (alpha * 255.0).round() as u8;
                (
                    OccurrenceSource::SolidColor {
                        rgb: [red, green, blue].map(|value| (value * 255.0).round() as u8),
                    },
                    (alpha != 255).then_some(alpha),
                    clip.source_range.start,
                )
            }
            SourceBinding::Registered {
                asset_id,
                content_sha256,
                probe_sha256,
                stream_index,
                media_kind,
                scene_range,
                source_clock,
                ..
            } => {
                if let Some(scene_range) = scene_range
                    && (scene_range.duration().is_err()
                        || clip.source_range.start < scene_range.start
                        || clip.source_range.end > scene_range.end)
                {
                    return Err(corrupt(
                        "Occurrence extends past the retained scene subclip",
                    ));
                }
                let source_start = if let Some(clock) = source_clock {
                    clock.relative_window(clip.source_range)?.start
                } else {
                    if clip.source_range.start < Rational::ZERO {
                        return Err(projects::source_clock::review_required());
                    }
                    clip.source_range.start
                };
                if track.kind != media_kind {
                    return Err(corrupt(
                        "Registered stream kind differs from the owning track",
                    ));
                }
                projects::validate_id(&asset_id)?;
                hash_text(&content_sha256)?;
                hash_text(&probe_sha256)?;
                (
                    OccurrenceSource::Registered {
                        asset_id,
                        content_sha256,
                        probe_sha256,
                        stream_index,
                        media_kind,
                        source_clock,
                    },
                    None,
                    source_start,
                )
            }
        };
    let picture_effects = entity.clip_effects()?;
    if track.kind != TrackKind::Video && !picture_effects.is_empty() {
        return Err(corrupt("Picture effect stack is attached to an audio clip"));
    }
    let gain_centidb = entity.clip_gain_centidb()?;
    let sequence_range = TimeRange {
        start: range.start.max(clip.sequence_start),
        end: range.end.min(end),
    };
    let source_time = |point: Rational| {
        source_start.checked_add(
            point
                .checked_sub(clip.sequence_start)?
                .checked_mul(clip.rate)?,
        )
    };
    Ok(Some(CapturedOccurrence {
        id: id.clone(),
        occurrence_id: clip.occurrence_id,
        source_id: clip.source_id,
        sequence_range,
        source_range: TimeRange {
            start: source_time(sequence_range.start)?,
            end: source_time(sequence_range.end)?,
        },
        rate: clip.rate,
        source,
        picture_effects,
        straight_alpha,
        gain_centidb,
    }))
}

/// Selected picture exports can use the frame grid without constraining audio.
#[derive(Clone, Copy)]
pub enum InterchangeGrid {
    Mixed,
    SelectedPicture,
}

pub fn capture_interchange_track<R: RenderRead>(
    read: &R,
    sequence_id: &EntityId,
    revision: Revision,
    range: TimeRange,
    track: &EntityId,
    grid: InterchangeGrid,
) -> Result<MixedCapture> {
    capture_mixed_range(
        read,
        sequence_id,
        revision,
        CaptureRange::Interchange { range, track, grid },
    )
}

pub fn capture_mixed<R: RenderRead>(
    read: &R,
    sequence_id: &EntityId,
    revision: Revision,
    range: TimeRange,
) -> Result<MixedCapture> {
    range.validate()?;
    capture_mixed_range(read, sequence_id, revision, CaptureRange::Interval(range))
}

pub fn capture_mixed_picture_window<R: RenderRead>(
    read: &R,
    sequence_id: &EntityId,
    revision: Revision,
    range: TimeRange,
) -> Result<MixedCapture> {
    range.validate()?;
    capture_mixed_range(
        read,
        sequence_id,
        revision,
        CaptureRange::VideoInterval(range),
    )
}

pub fn capture_mixed_frame<R: RenderRead>(
    read: &R,
    sequence_id: &EntityId,
    revision: Revision,
    at: Rational,
) -> Result<MixedCapture> {
    capture_mixed_range(read, sequence_id, revision, CaptureRange::VideoFrame(at))
}

#[derive(Serialize)]
pub struct StillCapture {
    pub frame: MixedCapture,
    pub picture: MixedCapture,
    pub output_frame: u64,
}

/// Retain the visible span before applying the output cadence. Trimming to a
/// single input-frame interval first can discard the source of a duplicate.
pub fn capture_still_with_cadence<R: RenderRead>(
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
        });
    };
    let raw = read
        .render_raw_entity(&occurrence.id, MAX_RAW_BYTES)?
        .ok_or_else(DomainError::object_not_found)?;
    let original: EntityEnvelope = serde_json::from_str(&raw)
        .map_err(|_| corrupt("Still cadence clip envelope is invalid"))?;
    let clip: Clip = original.payload("clip")?;
    if clip.duration
        > Rational::new(
            i64::from(crate::media_execution::MEDIA_RENDER_TIMEOUT_SECONDS),
            1,
        )?
    {
        return Err(DomainError::new(
            "STILL_CADENCE_CONTEXT_EXCEEDS_PROFILE",
            "The registered clip exceeds the 600-second still cadence context",
        ));
    }
    let read_picture = |range| {
        capture_mixed_range(
            read,
            sequence_id,
            revision,
            CaptureRange::VideoInterval(range),
        )
    };
    let context = read_picture(TimeRange {
        start: clip.sequence_start,
        end: clip.end()?,
    })?;
    let rate = context.settings.frame_rate;
    let output_frame = projects::grid_tick(at.checked_sub(context.range.start)?, rate)?;
    for span in crate::media::compile_mixed_picture(&context)? {
        let start = crate::media_execution::exact(&span.start_frame)?;
        let end = start + crate::media_execution::exact(&span.frame_count)?;
        if !(start..end).contains(&output_frame) {
            continue;
        }
        if span
            .window
            .as_ref()
            .is_none_or(|window| window.occurrence_id != occurrence.occurrence_id)
        {
            return Err(corrupt(
                "Still cadence selected a different visible occurrence",
            ));
        }
        let tick = Rational::new(rate.denominator(), rate.numerator())?;
        let position = |index| -> Result<Rational> {
            let index = i64::try_from(index)
                .map_err(|_| projects::limit("Still frame exceeds its grid budget"))?;
            context
                .range
                .start
                .checked_add(tick.checked_mul(Rational::new(index, 1)?)?)
        };
        let picture = read_picture(TimeRange {
            start: position(start)?,
            end: position(end)?,
        })?;
        return Ok(StillCapture {
            frame,
            picture,
            output_frame: output_frame - start,
        });
    }
    Err(corrupt(
        "Still cadence has no visible span at the selected time",
    ))
}

fn capture_mixed_range<R: RenderRead>(
    read: &R,
    sequence_id: &EntityId,
    revision: Revision,
    selection: CaptureRange<'_>,
) -> Result<MixedCapture> {
    let (header, header_raw) = capture_header(read, revision)?;
    let CaptureSequence {
        mut closure,
        settings,
        composition,
        audio_grid,
        track_ids,
        range,
    } = capture_sequence(
        read,
        &header.root_bin_id,
        header_raw.len(),
        sequence_id,
        selection,
        true,
    )?;
    let mut tracks = Vec::new();
    let mut unique_tracks = BTreeSet::new();
    let mut orders = BTreeSet::new();
    let mut in_range = BTreeSet::new();
    for id in track_ids {
        if !unique_tracks.insert(id.clone()) {
            return Err(corrupt("Compiler track index repeats identity"));
        }
        if let CaptureRange::Interchange { track, .. } = selection
            && id != *track
        {
            continue;
        }
        closure.load(&id)?;
        let entity = closure.entity(&id)?;
        let track: Track = entity.payload("track")?;
        if track.sequence_id != *sequence_id
            || entity.owner_id.as_ref() != Some(sequence_id)
            || !orders.insert(track.order)
        {
            return Err(corrupt("Compiler track ownership/order differs"));
        }
        let grid = match track.kind {
            TrackKind::Audio => audio_grid,
            TrackKind::Video => settings.frame_rate,
        };
        if track.grid != grid {
            return Err(corrupt("Track grid differs from sequence settings"));
        }
        if !entity.enabled
            || entity.semantic_scope == "annotation"
            || (matches!(
                selection,
                CaptureRange::VideoInterval(_) | CaptureRange::VideoFrame(_)
            ) && track.kind != TrackKind::Video)
        {
            continue;
        }
        if entity.semantic_scope != "entity" {
            return Err(unsupported("Compiler requires entity-scoped tracks"));
        }
        let clip_ids = read.clip_ids_for_render(sequence_id, &id, &track, range, MAX_CLIPS)?;
        if clip_ids.len() > MAX_CLIPS - in_range.len() {
            return Err(projects::limit("Compiler range exceeds128 clips"));
        }
        if clip_ids.len() > track.clip_count {
            return Err(corrupt(
                "Compiler interval count exceeds declared track clip count",
            ));
        }
        let gain_centidb = entity.track_gain_centidb()?;
        for clip_id in &clip_ids {
            if !in_range.insert(clip_id.clone()) {
                return Err(corrupt("Compiler interval index repeats identity"));
            }
            closure.queue(clip_id)?;
        }
        tracks.push((id, track, clip_ids, gain_centidb));
    }
    drain_and_check_root(&mut closure, header)?;
    let enabled_tracks = tracks
        .iter()
        .map(|(id, _, _, _)| id.clone())
        .collect::<BTreeSet<_>>();
    for entity in closure
        .entities
        .values()
        .filter(|entity| entity.kind == "clip" && entity.known())
    {
        let clip: Clip = entity.payload("clip")?;
        if clip.sequence_id == *sequence_id
            && enabled_tracks.contains(&clip.track_id)
            && clip.sequence_start < range.end
            && clip.end()? > range.start
            && !in_range.contains(&entity.id)
        {
            return Err(corrupt(
                "Compiler interval index omitted a captured intersecting clip",
            ));
        }
    }
    let mut occurrences = BTreeSet::new();
    let mut captured = Vec::new();
    for (id, track, clip_ids, gain_centidb) in tracks {
        let mut clips = Vec::new();
        for clip_id in clip_ids {
            if let Some(value) = occurrence(
                &closure,
                &header.root_bin_id,
                &id,
                &track,
                &clip_id,
                CaptureWindow { range, composition },
                &mut occurrences,
            )? {
                clips.push(value);
            }
        }
        clips.sort_by(|left, right| {
            left.sequence_range
                .start
                .cmp(&right.sequence_range.start)
                .then(left.id.cmp(&right.id))
        });
        if clips
            .windows(2)
            .any(|pair| pair[0].sequence_range.end > pair[1].sequence_range.start)
        {
            return Err(DomainError::new(
                "UNSUPPORTED_OVERLAP",
                "Compiler requires nonoverlapping clips within each track",
            ));
        }
        captured.push(CapturedTrack {
            id,
            kind: track.kind,
            order: track.order,
            gain_centidb,
            clips,
        });
    }
    captured.sort_by_key(|track| track.order);
    closure.facts.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(MixedCapture {
        project_id: header.id.clone(),
        project_revision: revision,
        sequence_id: sequence_id.clone(),
        range,
        settings,
        header_sha256: projects::hash(header_raw.as_bytes()),
        header_bytes: header_raw.len(),
        facts: closure.facts,
        tracks: captured,
        composition,
    })
}
