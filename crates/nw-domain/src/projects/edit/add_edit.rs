//! Resolve a playhead cut on the committed sequence, then apply the full linked split.
use super::*;
use crate::projects::persisted_records::CLIP_GAIN_EXTENSION;

pub(super) fn apply<R: ProjectRead>(
    edit: &mut Edit<'_, R>,
    ids: &mut AllocatedIds,
    input: super::super::add_edit::Input,
) -> Result<serde_json::Value> {
    let read = edit.read;
    input.validate()?;
    let sequence = read.entity(&input.sequence_id)?;
    sequence.semantics()?;
    if sequence.payload::<Sequence>("sequence")?.locked {
        return Err(DomainError::new(
            "ENTITY_LOCKED",
            "Add Edit sequence is locked",
        ));
    }

    let mut seeds = Vec::new();
    for id in &input.selected_clip_ids {
        let clip: Clip = read.entity(id)?.payload("clip")?;
        if clip.sequence_id != input.sequence_id {
            return Err(DomainError::object_not_found());
        }
        if crosses(&clip, input.at_sequence)? {
            seeds.push(id.clone());
        }
    }
    if seeds.is_empty()
        && let Some(track_id) = &input.target_track_id
    {
        let entity = read.entity(track_id)?;
        let track: Track = entity.payload("track")?;
        if track.sequence_id != input.sequence_id
            || entity.owner_id.as_ref() != Some(&input.sequence_id)
        {
            return Err(DomainError::object_not_found());
        }
        grid_tick(input.at_sequence, track.grid)?;
        let tick = Rational::new(track.grid.denominator(), track.grid.numerator())?;
        let end = input.at_sequence.checked_add(tick)?;
        for entity in read.intersecting(&input.sequence_id, track_id, input.at_sequence, end, 1)? {
            let clip: Clip = entity.payload("clip")?;
            if clip.sequence_id != input.sequence_id || clip.track_id != *track_id {
                return Err(DomainError::new(
                    "PROJECT_CORRUPT",
                    "Add Edit clip index identity differs",
                ));
            }
            if crosses(&clip, input.at_sequence)? {
                seeds.push(entity.id);
            }
        }
    }
    if seeds.is_empty() {
        return Ok(json!({"clip_ids":[],"no_change":true}));
    }

    let closure = expand_links(read, &seeds)?;
    let members: BTreeSet<_> = closure.iter().map(|entity| entity.id.clone()).collect();
    let mut tracks = BTreeSet::new();
    for entity in &closure {
        let clip: Clip = entity.payload("clip")?;
        if clip.sequence_id != input.sequence_id {
            return Err(DomainError::object_not_found());
        }
        validate_attributes(entity)?;
        for dependent in read.dependents(&entity.id, MAX_CLOSURE)? {
            if !members.contains(&dependent) {
                return Err(DomainError::new(
                    "UNSUPPORTED_SEMANTIC_NODE",
                    "Add Edit cannot split clips with dependent edits outside the link closure",
                ));
            }
        }
        tracks.insert(clip.track_id);
    }
    if closure.len() * 2 + tracks.len() > MAX_CHANGES {
        return Err(limit("Add Edit exceeds the project change budget"));
    }

    let right_ids = split_closure(edit, ids, closure, input.at_sequence)?;
    Ok(json!({"clip_ids":right_ids,"no_change":false}))
}

fn crosses(clip: &Clip, at: Rational) -> Result<bool> {
    Ok(clip.sequence_start < at && at < clip.end()?)
}

fn validate_attributes(entity: &EntityEnvelope) -> Result<()> {
    entity.semantics()?;
    // The existing split copies the full envelope and remaps legacy explicit clip links.
    // Admit only payload fields and extensions whose split meaning is established.
    let fields: BTreeMap<String, Box<serde_json::value::RawValue>> =
        serde_json::from_str(&entity.payload_json).map_err(|error| invalid(error.to_string()))?;
    if fields.keys().any(|key| {
        !matches!(
            key.as_str(),
            "sequence_id"
                | "track_id"
                | "source_id"
                | "occurrence_id"
                | "source_range"
                | "sequence_start"
                | "duration"
                | "rate"
                | "link_group_id"
                | "locked"
        )
    }) || entity.extensions.keys().any(|key| {
        key != asset_labels::KEY && (key != CLIP_GAIN_EXTENSION || !entity.clip_gain_codec())
    }) || entity
        .references
        .iter()
        .any(|reference| !matches!(reference.role.as_str(), "ownership" | "source" | "link"))
    {
        return Err(DomainError::new(
            "UNSUPPORTED_SEMANTIC_NODE",
            "Add Edit requires clips with supported plain source attributes",
        ));
    }
    Ok(())
}
