//! Resolve exact linked through-edit boundaries before changing any clip.
use super::*;
use crate::projects::persisted_records::CLIP_GAIN_EXTENSION;

struct Edge {
    track: EntityId,
    left: EntityId,
    right: EntityId,
    left_start: Rational,
}

pub(super) fn join<R: ProjectRead>(
    edit: &mut Edit<'_, R>,
    pairs: &[JoinThroughEditInput],
) -> Result<usize> {
    let read = edit.read;
    let mut edges = Vec::new();
    let mut sequence = None;
    let mut predecessors = BTreeSet::new();
    let mut successors = BTreeSet::new();
    for pair in pairs {
        let left = through_edit_tracks(read, &pair.left_id)?;
        let mut right = through_edit_tracks(read, &pair.right_id)?;
        if left.keys().ne(right.keys()) {
            return Err(through_edit_required());
        }
        if left.len() > MAX_CHANGES / 3 || edges.len() + left.len() > MAX_CHANGES {
            return Err(limit(
                "Through-edit join exceeds its track and clip change budget",
            ));
        }
        for (track, (entity, clip)) in left {
            let (following_entity, following) =
                right.remove(&track).ok_or_else(through_edit_required)?;
            edit.clip_context(&clip)?;
            edit.clip_context(&following)?;
            if clip.sequence_id != following.sequence_id
                || clip.source_id != following.source_id
                || clip.end()? != following.sequence_start
                || clip.source_range.end != following.source_range.start
                || entity.enabled != following_entity.enabled
                || entity.label != following_entity.label
                || entity.clip_effects()? != following_entity.clip_effects()?
                || entity.clip_gain_centidb()? != following_entity.clip_gain_centidb()?
                || asset_labels::read(&entity)? != asset_labels::read(&following_entity)?
                || !read
                    .dependents(&following_entity.id, MAX_CLOSURE)?
                    .is_empty()
            {
                return Err(through_edit_required());
            }
            let sequence_id = sequence.get_or_insert_with(|| clip.sequence_id.clone());
            if *sequence_id != clip.sequence_id {
                return Err(invalid("Join through edits in one sequence at a time"));
            }
            if !successors.insert(entity.id.clone())
                || !predecessors.insert(following_entity.id.clone())
            {
                return Err(invalid(
                    "Each expanded through-edit boundary must be unique",
                ));
            }
            edges.push(Edge {
                track,
                left: entity.id,
                right: following_entity.id,
                left_start: clip.sequence_start,
            });
        }
    }

    // A middle clip first absorbs its right neighbor, then transfers the full span to the left.
    edges.sort_unstable_by(|left, right| {
        right
            .left_start
            .cmp(&left.left_start)
            .then_with(|| left.track.cmp(&right.track))
    });
    for edge in &edges {
        let mut entity = edit.get(&edge.left)?;
        let mut clip: Clip = entity.payload("clip")?;
        let following: Clip = edit.get(&edge.right)?.payload("clip")?;
        clip.source_range.end = following.source_range.end;
        clip.duration = clip.source_range.duration()?;
        entity.update(&clip)?;
        edit.set(entity)?;
        edit.delete(&edge.right)?;
        edit.count(&edge.track, -1)?;
    }
    Ok(edges.len())
}

fn through_edit_required() -> DomainError {
    DomainError::new(
        "THROUGH_EDIT_REQUIRED",
        "Select adjacent halves of the same original source on every linked track",
    )
}

fn through_edit_tracks<R: ProjectRead>(
    read: &R,
    seed: &EntityId,
) -> Result<BTreeMap<EntityId, (EntityEnvelope, Clip)>> {
    let mut tracks = BTreeMap::new();
    for entity in link_selection(read, std::slice::from_ref(seed), 1)? {
        let clip: Clip = entity.payload("clip")?;
        let fields: BTreeMap<String, Box<serde_json::value::RawValue>> =
            serde_json::from_str(&entity.payload_json)
                .map_err(|error| invalid(error.to_string()))?;
        if entity.extensions.keys().any(|key| {
            key != effects::CLIP_EFFECTS_EXTENSION
                && key != asset_labels::KEY
                && (key != CLIP_GAIN_EXTENSION || !entity.clip_gain_codec())
        }) || entity
            .clip_effects()?
            .iter()
            .any(|item| matches!(item.effect, effects::PictureEffect::DipToBlack { .. }))
            || entity
                .references
                .iter()
                .any(|reference| !matches!(reference.role.as_str(), "ownership" | "source"))
            || fields.keys().any(|key| {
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
            })
        {
            return Err(DomainError::new(
                "UNSUPPORTED_SEMANTIC_NODE",
                "Through-edit join requires unmodified clip and link semantics",
            ));
        }
        if tracks
            .insert(clip.track_id.clone(), (entity, clip))
            .is_some()
        {
            return Err(through_edit_required());
        }
    }
    Ok(tracks)
}
