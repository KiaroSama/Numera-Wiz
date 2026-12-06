//! Apply exact, source-verified scene positions as one reversible timeline change.
use super::*;
use crate::scene_analysis::{Mode, PlaceSubclip};

pub(super) fn apply<R: ProjectRead>(
    edit: &mut Edit<'_, R>,
    ids: &mut AllocatedIds,
    mode: Mode,
    clip_id: &EntityId,
    source_offsets: &[Rational],
) -> Result<serde_json::Value> {
    let clip: Clip = edit.get(clip_id)?.payload("clip")?;
    let track = edit.clip_context(&clip)?;
    if clip.source_range.start < Rational::ZERO
        && !matches!(
            edit.get(&clip.source_id)?.payload::<SourceBinding>("source_binding")?,
            SourceBinding::Registered { source_clock: Some(clock), .. }
                if clock.axis == source_clock::Axis::OriginalPts
        )
    {
        return Err(source_clock::review_required());
    }
    let mut positions = Vec::with_capacity(source_offsets.len());
    for &offset in source_offsets {
        if offset <= clip.source_range.start || offset >= clip.source_range.end {
            return Err(invalid(
                "Scene boundary is outside the interior of the selected clip",
            ));
        }
        let position = clip
            .sequence_start
            .checked_add(offset.checked_sub(clip.source_range.start)?)?;
        grid_tick(position, track.grid)?;
        positions.push(position);
    }
    if positions.is_empty() || positions.windows(2).any(|window| window[0] >= window[1]) {
        return Err(invalid("Scene boundaries must be unique and increasing"));
    }

    let mut marker_ids = Vec::new();
    let mut clip_ids = Vec::new();
    let mut subclip_ids = Vec::new();
    match mode {
        Mode::Cuts => {
            // Each cut retains the original left closure, so earlier positions stay addressable.
            for &at in positions.iter().rev() {
                clip_ids.push(split_at(edit, ids, clip_id, at)?);
            }
        }
        Mode::Markers => {
            for (index, at) in positions.iter().copied().enumerate() {
                marker_ids.push(insert_marker(
                    edit,
                    ids,
                    SequenceMarkerInput {
                        sequence_id: clip.sequence_id.clone(),
                        name: format!("Scene change {}", index + 1),
                        at,
                        length: Rational::ZERO,
                        color: MarkerColor::Orange,
                        kind: MarkerKind::Standard,
                        comment: None,
                    },
                )?);
            }
        }
        Mode::Subclips => {
            let root = edit.read.header().root_bin_id.clone();
            let parent = edit.get(&root)?;
            parent.semantics()?;
            if parent.payload::<Bin>("bin")?.locked {
                return Err(DomainError::new("ENTITY_LOCKED", "Root bin is locked"));
            }
            let source = edit.get(&clip.source_id)?;
            let binding: SourceBinding = source.payload("source_binding")?;
            let edges: Vec<_> = std::iter::once(clip.source_range.start)
                .chain(source_offsets.iter().copied())
                .chain(std::iter::once(clip.source_range.end))
                .collect();
            for (index, edge) in edges.windows(2).enumerate() {
                let range = SourceSpan {
                    start: edge[0],
                    end: edge[1],
                };
                source_valid(&binding, &range, TrackKind::Video)?;
                let mut subclip = binding.clone();
                let SourceBinding::Registered { scene_range, .. } = &mut subclip else {
                    return Err(invalid("Scene subclip requires registered video"));
                };
                *scene_range = Some(range);
                let id = ids.next()?;
                edit.insert(EntityEnvelope::new(
                    &edit.read.header().id,
                    id.clone(),
                    "source_binding",
                    Some(root.clone()),
                    format!("Scene {}", index + 1),
                    &subclip,
                )?)?;
                edit.sources.push(subclip);
                subclip_ids.push(id);
            }
            edit.count(
                &root,
                i32::try_from(subclip_ids.len())
                    .map_err(|_| limit("Scene subclip count exceeds its bound"))?,
            )?;
        }
    }
    let clip_ids: Vec<_> = clip_ids.into_iter().rev().flatten().collect();
    Ok(
        json!({"positions": positions, "clip_ids": clip_ids, "marker_ids": marker_ids, "subclip_ids": subclip_ids}),
    )
}

pub(super) fn place_subclip<R: ProjectRead>(
    edit: &mut Edit<'_, R>,
    ids: &mut AllocatedIds,
    input: PlaceSubclip,
) -> Result<serde_json::Value> {
    let source = edit.get(&input.subclip_id)?;
    source.semantics()?;
    let SourceBinding::Registered {
        scene_range: Some(range),
        ..
    } = source.payload("source_binding")?
    else {
        return Err(invalid("Choose a retained scene subclip"));
    };
    let id = ids.next()?;
    let clip = Clip {
        sequence_id: input.sequence_id,
        track_id: input.track_id,
        source_id: input.subclip_id,
        occurrence_id: ids.next()?,
        source_range: range,
        sequence_start: input.sequence_start,
        duration: range.duration()?,
        rate: Rational::new(1, 1)?,
        link_group_id: None,
        locked: false,
    };
    edit.insert_occurrence(id.clone(), &clip)?;
    Ok(json!({"clip_ids": [id], "source_id": clip.source_id}))
}
