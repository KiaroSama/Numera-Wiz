//! Resolve a captured stream patch and its timeline closure as one reversible edit.
use super::*;
use crate::time::TimeRange;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExistingEdit {
    Shift,
    Keep {
        left_end: Option<Rational>,
        right_start: Option<Rational>,
    },
}

type Affected = BTreeMap<EntityId, (EntityEnvelope, ExistingEdit)>;

impl<R: ProjectRead> Edit<'_, R> {
    pub(super) fn place_patched(
        &mut self,
        input: PlacePatchedInput,
        bindings: Vec<SourceBinding>,
        root: &EntityId,
        ids: &mut AllocatedIds,
    ) -> Result<serde_json::Value> {
        input.validate()?;
        if bindings.len() != input.patches.len() {
            return Err(invalid(
                "Every source patch requires a frozen source binding",
            ));
        }
        let sequence = self.get(&input.sequence_id)?;
        sequence.semantics()?;
        let sequence = sequence.payload::<Sequence>("sequence")?;
        if sequence.locked {
            return Err(DomainError::new("ENTITY_LOCKED", "The sequence is locked"));
        }

        let mut placements = Vec::new();
        let mut windows = BTreeMap::new();
        let mut end = input.sequence_start;
        for (patch, binding) in input.patches.iter().zip(bindings) {
            let SourceBinding::Registered {
                asset_id,
                stream_index,
                ..
            } = &binding
            else {
                return Err(invalid(
                    "Source patches require physical registered streams",
                ));
            };
            if *asset_id != input.asset_id || *stream_index != patch.stream_index {
                return Err(invalid(
                    "The frozen binding differs from the captured source patch",
                ));
            }
            let track = self.patch_track(&input.sequence_id, &patch.track_id)?;
            source_valid(&binding, &patch.source_range, track.kind)?;
            let start = input.sequence_start.checked_add(patch.offset)?;
            let stop = start.checked_add(patch.source_range.duration()?)?;
            grid_tick(start, track.grid)?;
            grid_tick(stop, track.grid)?;
            end = end.max(stop);
            windows.insert(patch.track_id.clone(), TimeRange { start, end: stop });
            placements.push((
                PlaceInput {
                    sequence_id: input.sequence_id.clone(),
                    track_id: patch.track_id.clone(),
                    source: PlaceSource::Registered {
                        asset_id: asset_id.clone(),
                        stream_index: *stream_index,
                    },
                    source_range: patch.source_range,
                    source_clock: Some(PlaceSourceClock::AssetRelative),
                    sequence_start: start,
                    collision: "reject".into(),
                },
                binding,
            ));
        }

        let mut affected = Affected::new();
        let inserted = if input.collision == SourcePatchCollision::Insert {
            for track_id in windows.keys().chain(&input.sync_track_ids) {
                let track = self.patch_track(&input.sequence_id, track_id)?;
                grid_tick(input.sequence_start, track.grid)?;
                grid_tick(end, track.grid)?;
                self.capture_insert(
                    &input.sequence_id,
                    track_id,
                    input.sequence_start,
                    &mut affected,
                )?;
            }
            end.checked_sub(input.sequence_start)?
        } else {
            if input.collision == SourcePatchCollision::Overwrite {
                for (track, window) in windows {
                    for entity in self.read.intersecting(
                        &input.sequence_id,
                        &track,
                        window.start,
                        window.end,
                        MAX_CHANGES + 1,
                    )? {
                        let clip = indexed_clip(&entity, &input.sequence_id, &track)?;
                        let change = ExistingEdit::Keep {
                            left_end: (clip.sequence_start < window.start).then_some(window.start),
                            right_start: (clip.end()? > window.end).then_some(window.end),
                        };
                        capture(&mut affected, entity, change)?;
                    }
                }
            }
            Rational::ZERO
        };
        self.check_patched_links(&affected)?;
        self.apply_patched_closure(affected, inserted, ids)?;
        self.shift_patch_markers(&input, &sequence, inserted)?;

        let link_group = if placements.len() > 1 {
            let group = ids.next()?;
            validate_link_group_candidate(self.read, &group)?;
            Some(group)
        } else {
            None
        };
        let mut source_ids = Vec::with_capacity(placements.len());
        let mut clip_ids = Vec::with_capacity(placements.len());
        for (placement, binding) in placements {
            let (source_id, clip_id) = self.place(placement, binding, root, ids)?;
            if let Some(group) = &link_group {
                let mut entity = self.get(&clip_id)?;
                let mut clip: Clip = entity.payload("clip")?;
                clip.link_group_id = Some(group.clone());
                entity.update(&clip)?;
                self.set(entity)?;
            }
            source_ids.push(source_id);
            clip_ids.push(clip_id);
        }
        Ok(json!({"source_ids":source_ids,"clip_ids":clip_ids,"link_group_id":link_group}))
    }

    fn patch_track(&self, sequence: &EntityId, track_id: &EntityId) -> Result<Track> {
        let entity = self.get(track_id)?;
        entity.semantics()?;
        let track: Track = entity.payload("track")?;
        if track.sequence_id != *sequence || entity.owner_id.as_ref() != Some(sequence) {
            return Err(invalid(
                "Every destination and sync track must belong to the sequence",
            ));
        }
        if track.locked {
            return Err(DomainError::new(
                "ENTITY_LOCKED",
                "A destination or sync track is locked",
            ));
        }
        Ok(track)
    }

    fn capture_insert(
        &self,
        sequence: &EntityId,
        track: &EntityId,
        at: Rational,
        affected: &mut Affected,
    ) -> Result<()> {
        for entity in self
            .read
            .following(sequence, track, at, MAX_CHANGES - affected.len())?
        {
            let clip = indexed_clip(&entity, sequence, track)?;
            let action = if clip.sequence_start < at {
                ExistingEdit::Keep {
                    left_end: Some(at),
                    right_start: Some(at),
                }
            } else {
                ExistingEdit::Shift
            };
            capture(affected, entity, action)?;
        }
        Ok(())
    }

    fn check_patched_links(&self, affected: &Affected) -> Result<()> {
        let mut visited = BTreeSet::new();
        for (id, (_, original)) in affected {
            if !visited.insert(id.clone()) {
                continue;
            }
            for entity in expand_links(self.read, std::slice::from_ref(id))? {
                if affected.get(&entity.id).map(|(_, action)| action) != Some(original) {
                    return Err(DomainError::new(
                        "LINKED_TRACKS_REQUIRED",
                        "Every linked clip needs the same complete insert or overwrite transformation",
                    ));
                }
                visited.insert(entity.id);
            }
        }
        Ok(())
    }

    fn apply_patched_closure(
        &mut self,
        affected: Affected,
        inserted: Rational,
        ids: &mut AllocatedIds,
    ) -> Result<()> {
        let mut rights = BTreeMap::new();
        let mut remap = BTreeMap::new();
        let mut groups = BTreeMap::new();
        for (id, (mut entity, action)) in affected {
            let clip: Clip = entity.payload("clip")?;
            self.clip_context(&clip)?;
            let original_end = clip.end()?;
            match action {
                ExistingEdit::Shift => {
                    let mut clip = clip;
                    clip.sequence_start = clip.sequence_start.checked_add(inserted)?;
                    self.clip_context(&clip)?;
                    entity.update(&clip)?;
                    self.set(entity)?;
                }
                ExistingEdit::Keep {
                    left_end,
                    right_start,
                } => {
                    if let Some(end) = left_end {
                        let left = clip_slice(&clip, clip.sequence_start, end, Rational::ZERO)?;
                        self.clip_context(&left)?;
                        entity.update(&left)?;
                        self.set(entity.clone())?;
                    }
                    if let Some(start) = right_start {
                        let mut right = clip_slice(&clip, start, original_end, inserted)?;
                        self.clip_context(&right)?;
                        if left_end.is_some() {
                            right.occurrence_id = ids.next()?;
                            if let Some(group_id) = &clip.link_group_id {
                                let group = match groups.entry(group_id.clone()) {
                                    std::collections::btree_map::Entry::Occupied(entry) => {
                                        entry.into_mut()
                                    }
                                    std::collections::btree_map::Entry::Vacant(entry) => {
                                        let id = ids.next()?;
                                        validate_link_group_candidate(self.read, &id)?;
                                        entry.insert(id)
                                    }
                                };
                                right.link_group_id = Some(group.clone());
                            }
                            entity.id = ids.next()?;
                            remap.insert(id.clone(), entity.id.clone());
                            entity.update(&right)?;
                            rights.insert(id, entity);
                            self.count(&clip.track_id, 1)?;
                        } else {
                            entity.update(&right)?;
                            self.set(entity)?;
                        }
                    }
                    if left_end.is_none() && right_start.is_none() {
                        self.delete(&id)?;
                        self.count(&clip.track_id, -1)?;
                    }
                }
            }
        }
        for mut entity in rights.into_values() {
            for reference in &mut entity.references {
                if reference.role == "link" {
                    reference.target = remap.get(&reference.target).cloned().ok_or_else(|| {
                        invalid("A surviving clip cannot link outside its retained partition")
                    })?;
                }
            }
            self.insert(entity)?;
        }
        Ok(())
    }

    fn shift_patch_markers(
        &mut self,
        input: &PlacePatchedInput,
        sequence: &Sequence,
        duration: Rational,
    ) -> Result<()> {
        for id in &input.shift_marker_ids {
            let mut entity = self.get(id)?;
            entity.semantics()?;
            if entity.owner_id.as_ref() != Some(&input.sequence_id)
                || entity.semantic_scope != "annotation"
            {
                return Err(invalid(
                    "Every shifted marker must be owned by the captured sequence",
                ));
            }
            let mut marker: SequenceMarker = entity.payload("sequence_marker")?;
            if marker.at >= input.sequence_start {
                marker.at = marker.at.checked_add(duration)?;
            } else if marker.at.checked_add(marker.length)? > input.sequence_start {
                marker.length = marker.length.checked_add(duration)?;
            } else {
                continue;
            }
            marker.position_on(sequence.settings.frame_rate)?;
            entity.update(&marker)?;
            self.set(entity)?;
        }
        Ok(())
    }
}

fn indexed_clip(entity: &EntityEnvelope, sequence: &EntityId, track: &EntityId) -> Result<Clip> {
    let clip: Clip = entity.payload("clip")?;
    if clip.sequence_id != *sequence
        || clip.track_id != *track
        || entity.owner_id.as_ref() != Some(track)
    {
        return Err(DomainError::new(
            "PROJECT_CORRUPT",
            "The clip index differs from its timeline owner",
        ));
    }
    Ok(clip)
}

fn capture(affected: &mut Affected, entity: EntityEnvelope, change: ExistingEdit) -> Result<()> {
    if affected.len() >= MAX_CHANGES {
        return Err(limit("The insert or overwrite touches more than 128 clips"));
    }
    if affected
        .insert(entity.id.clone(), (entity, change))
        .is_some()
    {
        return Err(DomainError::new(
            "PROJECT_CORRUPT",
            "The clip index contains a repeated occurrence",
        ));
    }
    Ok(())
}

fn clip_slice(clip: &Clip, start: Rational, end: Rational, shift: Rational) -> Result<Clip> {
    let mut result = clip.clone();
    result.duration = end.checked_sub(start)?;
    result.sequence_start = start.checked_add(shift)?;
    result.source_range.start = clip
        .source_range
        .start
        .checked_add(start.checked_sub(clip.sequence_start)?)?;
    result.source_range.end = result.source_range.start.checked_add(result.duration)?;
    Ok(result)
}
