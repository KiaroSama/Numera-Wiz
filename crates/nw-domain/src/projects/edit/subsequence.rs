//! Copy the exact intersection of selected lanes into one independently editable sequence.
use super::*;
use crate::projects::{
    persisted_records::{CLIP_GAIN_EXTENSION, TRACK_GAIN_EXTENSION},
    subsequence::{Input, MAX_CLIPS},
};

struct CapturedTrack {
    entity: EntityEnvelope,
    payload: Track,
    clips: Vec<(EntityEnvelope, Clip)>,
}

pub(super) fn extract<R: ProjectRead>(
    edit: &mut Edit<'_, R>,
    input: Input,
    root: &EntityId,
    ids: &mut AllocatedIds,
) -> Result<serde_json::Value> {
    input.validate()?;
    let read = edit.read;
    let mut sequence = read.entity(&input.sequence_id)?;
    let mut settings: Sequence = sequence.payload("sequence")?;
    settings.settings.validate()?;
    validate_record(
        &sequence,
        &["settings", "track_count", "locked"],
        &[asset_labels::KEY],
    )?;
    let original_owner = sequence.owner_id.clone().ok_or_else(unsupported)?;
    check_references(&sequence, &original_owner, None)?;
    if settings.locked || read.entity(root)?.payload::<Bin>("bin")?.locked {
        return Err(DomainError::new(
            "ENTITY_LOCKED",
            "Subsequence extraction requires an unlocked sequence and destination bin",
        ));
    }
    let mut captured = Vec::with_capacity(input.track_ids.len());
    let mut clip_count = 0;
    let mut groups: BTreeMap<EntityId, BTreeSet<EntityId>> = BTreeMap::new();
    for id in &input.track_ids {
        let entity = read.entity(id)?;
        let payload: Track = entity.payload("track")?;
        if payload.sequence_id != input.sequence_id
            || entity.owner_id.as_ref() != Some(&input.sequence_id)
        {
            return Err(invalid(
                "Every selected track must belong to the source sequence",
            ));
        }
        validate_record(
            &entity,
            &[
                "sequence_id",
                "kind",
                "order",
                "grid",
                "clip_count",
                "locked",
            ],
            &[TRACK_GAIN_EXTENSION],
        )?;
        check_references(&entity, &input.sequence_id, None)?;
        if entity.extensions.contains_key(TRACK_GAIN_EXTENSION)
            && (entity.kind_version != 2 || payload.kind != TrackKind::Audio)
        {
            return Err(unsupported());
        }
        if payload.locked {
            return Err(DomainError::new(
                "ENTITY_LOCKED",
                "A selected subsequence track is locked",
            ));
        }
        let expected_grid = match payload.kind {
            TrackKind::Video => settings.settings.frame_rate,
            TrackKind::Audio => Rational::new(i64::from(settings.settings.sample_rate), 1)?,
        };
        if payload.grid != expected_grid {
            return Err(unsupported());
        }
        grid_tick(input.range.start, payload.grid)?;
        grid_tick(input.range.end, payload.grid)?;
        let clips = read.intersecting(
            &input.sequence_id,
            id,
            input.range.start,
            input.range.end,
            MAX_CLIPS - clip_count,
        )?;
        if clip_count + clips.len() > MAX_CLIPS {
            return Err(limit("Subsequence extraction covers at most 64 clips"));
        }
        clip_count += clips.len();
        let mut candidates = Vec::with_capacity(clips.len());
        for clip_entity in clips {
            let mut clip: Clip = clip_entity.payload("clip")?;
            if clip.sequence_id != input.sequence_id || clip.track_id != *id {
                return Err(DomainError::new(
                    "PROJECT_CORRUPT",
                    "The indexed clip is outside its source lane",
                ));
            }
            validate_record(
                &clip_entity,
                &[
                    "sequence_id",
                    "track_id",
                    "source_id",
                    "occurrence_id",
                    "source_range",
                    "sequence_start",
                    "duration",
                    "rate",
                    "link_group_id",
                    "locked",
                ],
                &[CLIP_GAIN_EXTENSION, asset_labels::KEY],
            )?;
            check_references(&clip_entity, id, Some(&clip.source_id))?;
            if (clip_entity.extensions.contains_key(CLIP_GAIN_EXTENSION)
                && (!clip_entity.clip_gain_codec() || payload.kind != TrackKind::Audio))
                || !read.dependents(&clip_entity.id, MAX_CLOSURE)?.is_empty()
            {
                return Err(unsupported());
            }
            edit.clip_context(&clip)?;
            let start = clip.sequence_start.max(input.range.start);
            let end = clip.end()?.min(input.range.end);
            if start >= end {
                return Err(DomainError::new(
                    "PROJECT_CORRUPT",
                    "The indexed clip does not intersect the selected range",
                ));
            }
            let source_start = clip
                .source_range
                .start
                .checked_add(start.checked_sub(clip.sequence_start)?)?;
            let duration = end.checked_sub(start)?;
            clip.source_range = SourceSpan {
                start: source_start,
                end: source_start.checked_add(duration)?,
            };
            clip.sequence_start = start.checked_sub(input.range.start)?;
            clip.duration = duration;
            if let Some(group) = &clip.link_group_id {
                groups
                    .entry(group.clone())
                    .or_default()
                    .insert(clip_entity.id.clone());
            }
            candidates.push((clip_entity, clip));
        }
        captured.push(CapturedTrack {
            entity,
            payload,
            clips: candidates,
        });
    }
    if clip_count == 0 {
        return Err(DomainError::new(
            "SUBSEQUENCE_EMPTY",
            "The selected range contains no clips on the selected tracks",
        ));
    }

    let mut mapped_groups = BTreeMap::new();
    for (group, captured_members) in groups {
        let members: BTreeSet<_> = read.dependents(&group, MAX_CLOSURE)?.into_iter().collect();
        if members.len() < 2 || members != captured_members {
            return Err(DomainError::new(
                "LINKED_TRACKS_REQUIRED",
                "Select every track and intersect every member of a copied link group",
            ));
        }
        let new_group = ids.next()?;
        validate_link_group_candidate(read, &new_group)?;
        mapped_groups.insert(group, new_group);
    }
    captured.sort_unstable_by_key(|track| track.payload.order);
    if captured
        .windows(2)
        .any(|pair| pair[0].payload.order == pair[1].payload.order)
    {
        return Err(DomainError::new(
            "PROJECT_CORRUPT",
            "Selected tracks have conflicting order",
        ));
    }
    let sequence_id = ids.next()?;
    settings.track_count = captured.len();
    sequence.id = sequence_id.clone();
    sequence.label = input.name;
    set_owner(&mut sequence, root);
    sequence.update(&settings)?;
    edit.insert(sequence)?;
    let mut tracks = Vec::with_capacity(captured.len());
    for (
        order,
        CapturedTrack {
            mut entity,
            mut payload,
            clips,
        },
    ) in captured.into_iter().enumerate()
    {
        let track_id = ids.next()?;
        entity.id = track_id.clone();
        set_owner(&mut entity, &sequence_id);
        payload.sequence_id = sequence_id.clone();
        payload.order = order as u32;
        payload.clip_count = clips.len();
        entity.update(&payload)?;
        edit.insert(entity)?;
        tracks.push(json!({"id":track_id,"kind":payload.kind}));
        for (mut entity, mut clip) in clips {
            entity.id = ids.next()?;
            set_owner(&mut entity, &track_id);
            clip.sequence_id = sequence_id.clone();
            clip.track_id = track_id.clone();
            clip.occurrence_id = ids.next()?;
            if let Some(group) = &clip.link_group_id {
                clip.link_group_id =
                    Some(mapped_groups.get(group).ok_or_else(unsupported)?.clone());
            }
            entity.update(&clip)?;
            edit.insert(entity)?;
        }
    }
    edit.count(root, 1)?;
    Ok(json!({"sequence_id":sequence_id,"tracks":tracks}))
}

fn validate_record(
    entity: &EntityEnvelope,
    allowed_fields: &[&str],
    allowed_extensions: &[&str],
) -> Result<()> {
    entity.semantics()?;
    let payload: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(&entity.payload_json).map_err(|error| invalid(error.to_string()))?;
    if entity.semantic_scope != "entity"
        || payload
            .keys()
            .any(|field| !allowed_fields.contains(&field.as_str()))
        || entity
            .extensions
            .keys()
            .any(|field| !allowed_extensions.contains(&field.as_str()))
    {
        return Err(unsupported());
    }
    asset_labels::read(entity).map(|_| ())
}

fn check_references(
    entity: &EntityEnvelope,
    owner: &EntityId,
    source: Option<&EntityId>,
) -> Result<()> {
    if entity.owner_id.as_ref() != Some(owner)
        || entity.references.len() != 1 + usize::from(source.is_some())
        || !entity
            .references
            .iter()
            .any(|edge| edge.role == "ownership" && &edge.target == owner)
        || source.is_some_and(|source| {
            !entity
                .references
                .iter()
                .any(|edge| edge.role == "source" && &edge.target == source)
        })
    {
        return Err(unsupported());
    }
    Ok(())
}

fn set_owner(entity: &mut EntityEnvelope, owner: &EntityId) {
    entity.owner_id = Some(owner.clone());
    for edge in &mut entity.references {
        if edge.role == "ownership" {
            edge.target = owner.clone();
        }
    }
}

fn unsupported() -> DomainError {
    DomainError::new(
        "UNSUPPORTED_SEMANTIC_NODE",
        "Subsequence extraction requires plain clip geometry and supported track metadata with no externally linked dependencies",
    )
}
