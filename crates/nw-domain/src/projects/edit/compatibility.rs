//! Validate affected project facts and exact semantic lock transitions.
use super::*;

// Validate a semantic no-op against the same complete closure without rewriting its bytes.
pub(super) fn validate_unchanged<R: ProjectRead>(
    read: &R,
    selected: &[EntityEnvelope],
) -> Result<()> {
    let patch = unchanged_patch(read, selected)?;
    check_compatibility(read, &patch)?;
    validate_patch_clips(read, &patch)
}

pub(super) fn unchanged_patch<R: ProjectRead>(
    read: &R,
    selected: &[EntityEnvelope],
) -> Result<ProjectPatch> {
    let changes = selected
        .iter()
        .map(|entity| {
            let raw = read
                .raw_entity(&entity.id)?
                .ok_or_else(DomainError::object_not_found)?;
            Ok(EntityChange {
                id: entity.id.clone(),
                before: Some(raw.clone()),
                after: Some(raw),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(ProjectPatch { changes })
}
/// A lock change may pass its own track's lock check only when it changes
/// exactly that bit. Inverse patches satisfy the same rule without a command
/// name exception, so a replay or undo cannot hide another change in the track.
fn track_lock_transition(patch: &ProjectPatch) -> Result<Option<&EntityId>> {
    let [change] = patch.changes.as_slice() else {
        return Ok(None);
    };
    let (Some(before), Some(after)) = (&change.before, &change.after) else {
        return Ok(None);
    };
    let mut before: EntityEnvelope =
        serde_json::from_str(before).map_err(|error| invalid(error.to_string()))?;
    let mut after: EntityEnvelope =
        serde_json::from_str(after).map_err(|error| invalid(error.to_string()))?;
    if before.kind != "track" || after.kind != "track" || !before.known() || !after.known() {
        return Ok(None);
    }
    let old: Track = before.payload("track")?;
    let mut updated: Track = after.payload("track")?;
    if old.locked == updated.locked {
        return Ok(None);
    }
    updated.locked = old.locked;
    before.update(&old)?;
    after.update(&updated)?;
    Ok((before.bytes()? == after.bytes()?).then_some(&change.id))
}

// Only a patch made entirely of clip lock-bit changes can pass the clip locks in its closure.
// Normalizing just that field also admits inverse patches that restore a missing legacy lock bit.
fn clip_lock_transition(patch: &ProjectPatch) -> Result<bool> {
    if patch.changes.is_empty() {
        return Ok(false);
    }
    for change in &patch.changes {
        let (Some(before), Some(after)) = (&change.before, &change.after) else {
            return Ok(false);
        };
        let mut before: EntityEnvelope =
            serde_json::from_str(before).map_err(|error| invalid(error.to_string()))?;
        let mut after: EntityEnvelope =
            serde_json::from_str(after).map_err(|error| invalid(error.to_string()))?;
        if before.kind != "clip" || after.kind != "clip" || !before.known() || !after.known() {
            return Ok(false);
        }
        if before.payload::<Clip>("clip")?.locked == after.payload::<Clip>("clip")?.locked {
            return Ok(false);
        }
        let normalized = json!({"locked": false});
        before.update(&normalized)?;
        after.update(&normalized)?;
        if before.bytes()? != after.bytes()? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Check both images of the affected closure. Ownership visits ancestors, never siblings.
pub fn check_compatibility<R: ProjectRead>(read: &R, patch: &ProjectPatch) -> Result<()> {
    read.header().writable()?;
    check_affected_closure(read, patch, clip_lock_transition(patch)?)
}

fn replaced_registered_asset(previous: &str, updated: &EntityEnvelope) -> Result<bool> {
    let SourceBinding::Registered { asset_id, .. } = updated.payload("source_binding")? else {
        return Ok(false);
    };
    let prior: EntityEnvelope =
        serde_json::from_str(previous).map_err(|error| invalid(error.to_string()))?;
    if prior.kind != "source_binding" || !prior.known() {
        return Ok(false);
    }
    Ok(matches!(
        prior.payload::<SourceBinding>("source_binding")?,
        SourceBinding::Registered { asset_id: old, .. } if old != asset_id
    ))
}

pub(super) fn check_affected_closure<R: ProjectRead>(
    read: &R,
    patch: &ProjectPatch,
    allow_clip_locks: bool,
) -> Result<()> {
    let lock_transition = track_lock_transition(patch)?;
    let mut queue: VecDeque<_> = patch.changes.iter().map(|c| c.id.clone()).collect();
    queue.push_back(read.header().root_bin_id.clone());
    let mut seen = BTreeSet::new();
    let mut link_groups = BTreeSet::new();
    while let Some(id) = queue.pop_front() {
        if !seen.insert(id.clone()) {
            continue;
        }
        if seen.len() > MAX_CLOSURE {
            return Err(limit("Affected semantic closure exceeds 256 entities"));
        }
        let change = patch.changes.iter().find(|c| c.id == id);
        let images = if let Some(change) = change {
            change
                .before
                .iter()
                .map(|raw| (raw.clone(), false))
                .chain(change.after.iter().map(|raw| (raw.clone(), true)))
                .collect::<Vec<_>>()
        } else {
            vec![(
                read.raw_entity(&id)?
                    .ok_or_else(DomainError::object_not_found)?,
                true,
            )]
        };
        if images.is_empty() {
            return Err(DomainError::object_not_found());
        }
        for (raw, after_image) in images {
            let entity: EntityEnvelope =
                serde_json::from_str(&raw).map_err(|e| invalid(e.to_string()))?;
            if entity.id != id || entity.project_id != read.header().id {
                return Err(DomainError::new(
                    "PROJECT_CORRUPT",
                    "Affected entity identity differs",
                ));
            }
            entity.validate()?;
            entity.semantics()?;
            if after_image
                && entity.kind == "source_binding"
                && entity.known()
                && let Some(previous) = change.and_then(|change| change.before.as_deref())
                && replaced_registered_asset(previous, &entity)?
            {
                queue.extend(read.source_clip_ids(&id, MAX_CHANGES)?);
            }
            let mut required = Vec::new();
            let locked = if entity.known() {
                match entity.kind.as_str() {
                    "bin" => entity.payload::<Bin>("bin")?.locked,
                    "sequence" => entity.payload::<Sequence>("sequence")?.locked,
                    "track" => {
                        let track: Track = entity.payload("track")?;
                        required.push(track.sequence_id);
                        track.locked
                    }
                    "clip" => {
                        let clip: Clip = entity.payload("clip")?;
                        required.extend([clip.sequence_id, clip.track_id, clip.source_id]);
                        // A link-group identity is an index key, not a required entity row.
                        if let Some(group) = clip.link_group_id {
                            link_groups.insert(group.clone());
                            queue.extend(read.dependents(&group, MAX_CLOSURE)?);
                        }
                        clip.locked && !allow_clip_locks
                    }
                    _ => false,
                }
            } else {
                false
            };
            if locked && lock_transition != Some(&id) {
                return Err(DomainError::new(
                    "ENTITY_LOCKED",
                    "Affected ownership/semantic closure contains a locked entity",
                ));
            }
            required.extend(entity.owner_id);
            required.extend(entity.references.into_iter().map(|r| r.target));
            // Before images can refer to jointly deleted entities, while after images
            // must refer to entities that actually survive or are inserted by this patch.
            for target in required {
                if link_groups.contains(&target) {
                    continue;
                }
                let exists = if let Some(change) = patch.changes.iter().find(|c| c.id == target) {
                    if after_image {
                        change.after.is_some()
                    } else {
                        change.before.is_some()
                    }
                } else {
                    read.raw_entity(&target)?.is_some()
                };
                if !exists {
                    return Err(DomainError::object_not_found());
                }
                queue.push_back(target);
            }
        }
        queue.extend(read.dependents(&id, MAX_CLOSURE)?);
    }
    Ok(())
}
pub fn validate_patch_clips<R: ProjectRead>(read: &R, patch: &ProjectPatch) -> Result<()> {
    if clip_lock_transition(patch)? {
        // The lock flag is independent of clip timing, source and collision checks.
        return Ok(());
    }
    let lock_transition = track_lock_transition(patch)?;
    let edit = Edit {
        read,
        changes: patch
            .changes
            .iter()
            .map(|c| (c.id.clone(), c.clone()))
            .collect(),
        sources: Vec::new(),
    };
    let ids: BTreeSet<_> = patch.changes.iter().map(|c| c.id.clone()).collect();
    let mut after_clips = Vec::new();
    for change in &patch.changes {
        if let Some(raw) = &change.after {
            let entity: EntityEnvelope =
                serde_json::from_str(raw).map_err(|e| invalid(e.to_string()))?;
            if entity.kind == "clip" {
                let clip: Clip = entity.payload("clip")?;
                let track = edit.clip_context(&clip)?;
                if track.kind != TrackKind::Audio && entity.clip_gain_centidb()? != 0 {
                    return Err(invalid("Audio gain requires an audio clip"));
                }
                after_clips.push((entity.id, clip));
            }
        }
        if let Some(raw) = &change.before {
            let entity: EntityEnvelope =
                serde_json::from_str(raw).map_err(|e| invalid(e.to_string()))?;
            // Undo cannot bypass a lock in the currently captured state.
            match entity.kind.as_str() {
                "clip" => {
                    let c: Clip = entity.payload("clip")?;
                    if c.locked {
                        return Err(DomainError::new("ENTITY_LOCKED", "Clip is locked"));
                    }
                }
                "track" => {
                    let t: Track = entity.payload("track")?;
                    if t.locked && lock_transition != Some(&change.id) {
                        return Err(DomainError::new("ENTITY_LOCKED", "Track is locked"));
                    }
                }
                "sequence" => {
                    let s: Sequence = entity.payload("sequence")?;
                    if s.locked {
                        return Err(DomainError::new("ENTITY_LOCKED", "Sequence is locked"));
                    }
                }
                "bin" => {
                    let b: Bin = entity.payload("bin")?;
                    if b.locked {
                        return Err(DomainError::new("ENTITY_LOCKED", "Bin is locked"));
                    }
                }
                _ => {}
            }
        }
    }
    for (id, clip) in &after_clips {
        for other in read.intersecting(
            &clip.sequence_id,
            &clip.track_id,
            clip.sequence_start,
            clip.end()?,
            MAX_CHANGES + 1,
        )? {
            if !ids.contains(&other.id) {
                return Err(DomainError::new(
                    "CLIP_COLLISION",
                    "Placement overlaps an existing clip on this track",
                ));
            }
        }
        for (other_id, other) in &after_clips {
            if id != other_id
                && clip.track_id == other.track_id
                && clip.sequence_start < other.end()?
                && clip.end()? > other.sequence_start
            {
                return Err(DomainError::new(
                    "CLIP_COLLISION",
                    "Edited clips overlap on the same track",
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MemRead {
        header: ProjectHeader,
        entities: BTreeMap<EntityId, String>,
    }

    impl ProjectRead for MemRead {
        fn header(&self) -> &ProjectHeader {
            &self.header
        }
        fn raw_entity(&self, id: &EntityId) -> Result<Option<String>> {
            Ok(self.entities.get(id).cloned())
        }
        fn has_dependency_target(&self, id: &EntityId) -> Result<bool> {
            Ok(self.entities.contains_key(id))
        }
        fn dependents(&self, _id: &EntityId, _limit: usize) -> Result<Vec<EntityId>> {
            Ok(Vec::new())
        }
        fn source_clip_ids(&self, _id: &EntityId, _limit: usize) -> Result<Vec<EntityId>> {
            Ok(Vec::new())
        }
        fn intersecting(
            &self,
            _s: &EntityId,
            _t: &EntityId,
            _a: Rational,
            _b: Rational,
            _l: usize,
        ) -> Result<Vec<EntityEnvelope>> {
            Ok(Vec::new())
        }
        fn following(
            &self,
            _s: &EntityId,
            _t: &EntityId,
            _f: Rational,
            _l: usize,
        ) -> Result<Vec<EntityEnvelope>> {
            Ok(Vec::new())
        }
    }

    #[test]
    fn link_group_reference_allowed_while_dangling_reference_fails() {
        let pid = ProjectId("11111111-1111-4111-8111-111111111111".into());
        let root_id = EntityId("22222222-2222-4222-8222-222222222222".into());
        let seq_id = EntityId("33333333-3333-4333-8333-333333333333".into());
        let track_id = EntityId("44444444-4444-4444-8444-444444444444".into());
        let source_id = EntityId("55555555-5555-4555-8555-555555555555".into());
        let clip_id = EntityId("66666666-6666-4666-8666-666666666666".into());
        let group_id = EntityId("77777777-7777-4777-8777-777777777777".into());
        let dangling_id = EntityId("88888888-8888-4888-8888-888888888888".into());
        let header = ProjectHeader {
            envelope_version: 1,
            schema_major: 1,
            id: pid.clone(),
            creator: "test".into(),
            name: "p".into(),
            revision: Revision(0),
            root_bin_id: root_id.clone(),
            entity_count: 5,
            sequence_count: 1,
            history_root: "0".repeat(64),
            materialized_revision: Revision(0),
            change_digest: "0".repeat(64),
            compatibility: "read_write".into(),
            extensions: BTreeMap::new(),
        };
        let one = Rational::new(1, 1).unwrap();
        let root = EntityEnvelope::new(
            &pid,
            root_id.clone(),
            "bin",
            None,
            "Root".into(),
            &Bin {
                member_count: 1,
                locked: false,
            },
        )
        .unwrap();
        let seq = EntityEnvelope::new(
            &pid,
            seq_id.clone(),
            "sequence",
            Some(root_id.clone()),
            "Seq".into(),
            &Sequence {
                settings: SequenceSettings {
                    width: 64,
                    height: 64,
                    frame_rate: Rational::new(24, 1).unwrap(),
                    sample_rate: 48000,
                    audio_layout: "stereo".into(),
                    composition: None,
                },
                track_count: 1,
                locked: false,
            },
        )
        .unwrap();
        let track = EntityEnvelope::new(
            &pid,
            track_id.clone(),
            "track",
            Some(seq_id.clone()),
            "V1".into(),
            &Track {
                sequence_id: seq_id.clone(),
                kind: TrackKind::Video,
                order: 0,
                grid: Rational::new(1, 24).unwrap(),
                clip_count: 1,
                locked: false,
            },
        )
        .unwrap();
        let source = EntityEnvelope::new(
            &pid,
            source_id.clone(),
            "source_binding",
            Some(root_id.clone()),
            "Src".into(),
            &SourceBinding::SolidColor {
                rgba: [0.0, 0.0, 0.0, 1.0],
                duration: one,
            },
        )
        .unwrap();
        let mut clip = EntityEnvelope::new(
            &pid,
            clip_id.clone(),
            "clip",
            Some(track_id.clone()),
            "Clip".into(),
            &Clip {
                sequence_id: seq_id,
                track_id,
                source_id,
                occurrence_id: clip_id.clone(),
                source_range: SourceSpan {
                    start: Rational::ZERO,
                    end: one,
                },
                sequence_start: Rational::ZERO,
                duration: one,
                rate: one,
                link_group_id: Some(group_id.clone()),
                locked: false,
            },
        )
        .unwrap();
        clip.references.push(EntityReference {
            role: "link".into(),
            target: group_id,
        });
        let mut entities = BTreeMap::new();
        for e in [root, seq, track, source, clip.clone()] {
            entities.insert(e.id.clone(), e.bytes().unwrap());
        }
        let read = MemRead { header, entities };
        let ok_patch = ProjectPatch {
            changes: vec![EntityChange {
                id: clip_id.clone(),
                before: Some(clip.bytes().unwrap()),
                after: Some(clip.bytes().unwrap()),
            }],
        };
        check_compatibility(&read, &ok_patch).unwrap();
        let mut bad = clip;
        bad.references.push(EntityReference {
            role: "link".into(),
            target: dangling_id,
        });
        let err_patch = ProjectPatch {
            changes: vec![EntityChange {
                id: clip_id,
                before: Some(bad.bytes().unwrap()),
                after: Some(bad.bytes().unwrap()),
            }],
        };
        assert_eq!(
            check_compatibility(&read, &err_patch).unwrap_err().code,
            "OBJECT_NOT_FOUND"
        );
    }
}
