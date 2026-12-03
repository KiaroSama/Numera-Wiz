//! Apply reviewed editor actions to one bounded set of project changes.
use super::*;

pub fn resolve_edit<R: ProjectRead>(
    read: &R,
    intent: ProjectEditIntent,
    mut ids: AllocatedIds,
) -> Result<ResolvedEdit> {
    read.header().writable()?;
    let mut edit = Edit {
        read,
        changes: BTreeMap::new(),
        sources: Vec::new(),
    };
    let root = read.header().root_bin_id.clone();
    let created = match intent {
        ProjectEditIntent::CreateBin(input) => {
            label(&input.name)?;
            let parent = edit.get(&input.parent_id)?;
            parent.semantics()?;
            if parent.payload::<Bin>("bin")?.locked {
                return Err(DomainError::new("ENTITY_LOCKED", "Parent bin is locked"));
            }
            let bin_id = ids.next()?;
            edit.insert(EntityEnvelope::new(
                &read.header().id,
                bin_id.clone(),
                "bin",
                Some(input.parent_id.clone()),
                input.name,
                &Bin {
                    member_count: 0,
                    locked: false,
                },
            )?)?;
            edit.count(&input.parent_id, 1)?;
            json!({"bin_id":bin_id})
        }
        ProjectEditIntent::RenameBin(input) => {
            label(&input.name)?;
            let mut entity = edit.get(&input.bin_id)?;
            entity.semantics()?;
            if entity.payload::<Bin>("bin")?.locked {
                return Err(DomainError::new("ENTITY_LOCKED", "Bin is locked"));
            }
            if entity.label != input.name {
                entity.label = input.name;
                edit.set(entity)?;
            } else {
                validate_unchanged(read, &[entity])?;
            }
            json!({"bin_id":input.bin_id})
        }
        ProjectEditIntent::RenameClip(input) => clip_rename_edit::rename(&mut edit, input)?,
        ProjectEditIntent::Sequence(input) => {
            label(&input.name)?;
            input.settings.validate()?;
            if input.tracks.is_empty() || input.tracks.len() > 64 {
                return Err(limit("Sequence requires 1-64 explicit tracks"));
            }
            let bin: Bin = read.entity(&root)?.payload("bin")?;
            if bin.locked {
                return Err(DomainError::new("ENTITY_LOCKED", "Root bin is locked"));
            }
            let sequence_id = ids.next()?;
            let mut tracks = Vec::new();
            for (order, track) in input.tracks.iter().enumerate() {
                label(&track.name)?;
                let id = ids.next()?;
                let payload = Track {
                    sequence_id: sequence_id.clone(),
                    kind: track.kind,
                    order: order as u32,
                    grid: match track.kind {
                        TrackKind::Video => input.settings.frame_rate,
                        TrackKind::Audio => {
                            Rational::new(i64::from(input.settings.sample_rate), 1)?
                        }
                    },
                    clip_count: 0,
                    locked: false,
                };
                edit.insert(EntityEnvelope::new(
                    &read.header().id,
                    id.clone(),
                    "track",
                    Some(sequence_id.clone()),
                    track.name.clone(),
                    &payload,
                )?)?;
                tracks.push(json!({"id":id,"kind":track.kind}));
            }
            let payload = Sequence {
                settings: input.settings,
                track_count: tracks.len(),
                locked: false,
            };
            edit.insert(EntityEnvelope::new(
                &read.header().id,
                sequence_id.clone(),
                "sequence",
                Some(root.clone()),
                input.name,
                &payload,
            )?)?;
            edit.count(&root, 1)?;
            json!({"sequence_id":sequence_id,"tracks":tracks})
        }
        ProjectEditIntent::Marker(input) => {
            let marker_id = insert_marker(&mut edit, &mut ids, input)?;
            json!({"marker_id":marker_id})
        }
        ProjectEditIntent::UpdateMarker(input) => {
            label(&input.name)?;
            let target = SequenceMarkerTarget {
                sequence_id: input.sequence_id,
                marker_id: input.marker_id,
            };
            let (mut entity, before) = marker_record(&edit, &target)?;
            let sequence = writable_marker_sequence(&edit, &target.sequence_id)?;
            let after = SequenceMarker {
                at: input.at,
                length: input.length,
                color: input.color,
                kind: input.kind.unwrap_or(before.kind),
                comment: input.comment.filter(|text| !text.is_empty()),
            };
            after.position_on(sequence.settings.frame_rate)?;
            if before != after || entity.label != input.name {
                entity.label = input.name;
                let mut updates =
                    serde_json::to_value(&after).map_err(|error| invalid(error.to_string()))?;
                if before.comment.is_some() && after.comment.is_none() {
                    updates["comment"] = serde_json::Value::Null;
                }
                if before.kind != after.kind {
                    updates["marker_kind"] = json!(after.kind);
                }
                entity.update(&updates)?;
                edit.set(entity)?;
            }
            json!({"marker_id":target.marker_id})
        }
        ProjectEditIntent::RemoveMarker(input) => {
            marker_record(&edit, &input)?;
            writable_marker_sequence(&edit, &input.sequence_id)?;
            edit.delete(&input.marker_id)?;
            json!({})
        }
        ProjectEditIntent::Place(input, source) => {
            let (source_id, clip_id) = edit.place(*input, source, &root, &mut ids)?;
            json!({"source_id":source_id,"clip_ids":[clip_id]})
        }
        ProjectEditIntent::PlacePatched(input, sources) => {
            edit.place_patched(input, sources, &root, &mut ids)?
        }
        ProjectEditIntent::Duplicate(input) => edit.duplicate_clips(input, &mut ids)?,
        ProjectEditIntent::ImportCuts {
            target,
            document_sha256,
            placements,
        } => {
            let (first, _) = placements
                .first()
                .ok_or_else(|| invalid("Interchange document has no cuts"))?;
            let sequence_id = first.sequence_id.clone();
            let track_id = first.track_id.clone();
            let track = edit.get(&track_id)?.payload::<Track>("track")?;
            match target {
                CutTrack::Edl(frame_rate) => {
                    let sequence = edit.get(&sequence_id)?.payload::<Sequence>("sequence")?;
                    if track.sequence_id != sequence_id
                        || track.kind != TrackKind::Video
                        || sequence.settings.frame_rate != frame_rate
                        || track.grid != frame_rate
                    {
                        return Err(DomainError::new(
                            "EDL_GRID_MISMATCH",
                            "EDL requires a picture track on the matching frame grid",
                        ));
                    }
                }
                CutTrack::Exact {
                    kind,
                    range,
                    mismatch,
                } => {
                    if track.sequence_id != sequence_id || track.kind != kind {
                        return Err(DomainError::new(
                            mismatch,
                            "Source and destination track kinds must match",
                        ));
                    }
                    range.validate()?;
                    grid_tick(range.start, track.grid)?;
                    grid_tick(range.end, track.grid)?;
                    if !read
                        .intersecting(&sequence_id, &track_id, range.start, range.end, MAX_CHANGES)?
                        .is_empty()
                    {
                        return Err(DomainError::new(
                            "CLIP_COLLISION",
                            "The interchange destination range must be empty",
                        ));
                    }
                }
            }
            let mut source_ids = Vec::with_capacity(placements.len());
            let mut clip_ids = Vec::with_capacity(placements.len());
            for (input, source) in placements {
                if input.sequence_id != sequence_id || input.track_id != track_id {
                    return Err(invalid("Imported cuts must share one track"));
                }
                let (source_id, clip_id) = edit.place(input, source, &root, &mut ids)?;
                source_ids.push(source_id);
                clip_ids.push(clip_id);
            }
            json!({"document_sha256":document_sha256,"source_ids":source_ids,"clip_ids":clip_ids})
        }
        ProjectEditIntent::Link(input) => {
            let selected = link_selection(read, &input.clip_ids, 2)?;
            validate_unchanged(read, &selected)?;
            let clip_ids = selected
                .iter()
                .map(|entity| entity.id.clone())
                .collect::<Vec<_>>();
            let existing = selected[0].payload::<Clip>("clip")?.link_group_id;
            if let Some(group) = existing {
                let mut common = true;
                for entity in &selected {
                    common &=
                        entity.payload::<Clip>("clip")?.link_group_id.as_ref() == Some(&group);
                }
                if common {
                    return edit.finish(json!({"link_group_id":group,"clip_ids":clip_ids}));
                }
            }
            let group = ids.next()?;
            validate_link_group_candidate(read, &group)?;
            for mut entity in selected {
                let mut clip: Clip = entity.payload("clip")?;
                clip.link_group_id = Some(group.clone());
                entity.update(&clip)?;
                edit.set(entity)?;
            }
            json!({"link_group_id":group,"clip_ids":clip_ids})
        }
        ProjectEditIntent::Unlink(input) => {
            let selected = link_selection(read, &input.clip_ids, 1)?;
            // Validate even unchanged members before updating or serializing any member.
            validate_unchanged(read, &selected)?;
            let clip_ids = selected
                .iter()
                .map(|entity| entity.id.clone())
                .collect::<Vec<_>>();
            for mut entity in selected {
                let mut clip: Clip = entity.payload("clip")?;
                if clip.link_group_id.is_none()
                    && !entity
                        .references
                        .iter()
                        .any(|reference| reference.role == "link")
                {
                    continue;
                }
                clip.link_group_id = None;
                entity
                    .references
                    .retain(|reference| reference.role != "link");
                entity.update(&clip)?;
                edit.set(entity)?;
            }
            json!({"clip_ids":clip_ids})
        }
        ProjectEditIntent::Move(input) => {
            if input.collision != "reject" || input.link_policy != "expand" {
                return Err(invalid(
                    "Move requires collision:reject and link_policy:expand",
                ));
            }
            let destination = if let Some(track_id) = input.target_track_id.as_ref() {
                let [primary] = input.clip_ids.as_slice() else {
                    return Err(invalid(
                        "A destination track requires one explicitly selected clip",
                    ));
                };
                Some((primary, track_id))
            } else {
                None
            };
            let selected = expand_links(read, &input.clip_ids)?;
            if input.delta == Rational::ZERO {
                validate_unchanged(read, &selected)?;
                if destination.is_none() {
                    return edit.finish(json!({}));
                }
            }
            for mut entity in selected {
                let mut clip: Clip = entity.payload("clip")?;
                let target = destination.and_then(|(primary, track_id)| {
                    (primary == &entity.id && track_id != &clip.track_id).then_some(track_id)
                });
                if input.delta == Rational::ZERO && target.is_none() {
                    continue;
                }
                let origin = edit.clip_context(&clip)?;
                if let Some(track_id) = target {
                    let track = edit.get(track_id)?;
                    track.semantics()?;
                    let destination = track.payload::<Track>("track")?;
                    if destination.sequence_id != clip.sequence_id
                        || track.owner_id.as_ref() != Some(&clip.sequence_id)
                        || destination.kind != origin.kind
                    {
                        return Err(invalid(
                            "A move target must be a same-kind track in this sequence",
                        ));
                    }
                    edit.count(&clip.track_id, -1)?;
                    edit.count(track_id, 1)?;
                    clip.track_id = track_id.clone();
                    entity.owner_id = Some(track_id.clone());
                    if let Some(reference) = entity
                        .references
                        .iter_mut()
                        .find(|reference| reference.role == "ownership")
                    {
                        reference.target = track_id.clone();
                    } else {
                        entity.references.push(EntityReference {
                            role: "ownership".into(),
                            target: track_id.clone(),
                        });
                    }
                }
                clip.sequence_start = clip.sequence_start.checked_add(input.delta)?;
                edit.clip_context(&clip)?;
                entity.update(&clip)?;
                edit.set(entity)?;
            }
            json!({})
        }
        ProjectEditIntent::Split(input) => {
            if input.link_policy != "expand" {
                return Err(invalid("Split requires link_policy:expand"));
            }
            let primary: Clip = read.entity(&input.clip_id)?.payload("clip")?;
            if input.at_sequence == primary.sequence_start || input.at_sequence == primary.end()? {
                validate_unchanged(
                    read,
                    &expand_links(read, std::slice::from_ref(&input.clip_id))?,
                )?;
                return edit.finish(json!({"clip_ids":[],"no_change":true}));
            }
            let right_ids = split_at(&mut edit, &mut ids, &input.clip_id, input.at_sequence)?;
            json!({"clip_ids":right_ids,"no_change":right_ids.is_empty()})
        }
        ProjectEditIntent::ApplyScenes(mode, clip, points) => {
            scene_apply::apply(&mut edit, &mut ids, mode, &clip, &points)?
        }
        ProjectEditIntent::PlaceSceneSubclip(input) => {
            scene_apply::place_subclip(&mut edit, &mut ids, input)?
        }
        ProjectEditIntent::UpdateNotes(input) => {
            notes::validate(&input.body)?;
            let mut entity = edit.get(&root)?;
            entity.semantics()?;
            if entity.payload::<Bin>("bin")?.locked {
                return Err(DomainError::new(
                    "ENTITY_LOCKED",
                    "Project notes are in a locked root bin",
                ));
            }
            let existing: notes::RootField = entity.payload("bin")?;
            if input.body != existing.project_note {
                entity.update(&notes::RootField {
                    project_note: input.body,
                })?;
                edit.set(entity)?;
            }
            json!({})
        }
        ProjectEditIntent::UpdateCaptions(input) => {
            captions::update(&mut edit, input)?;
            json!({})
        }
        ProjectEditIntent::SplitCaption(input) => {
            captions::split(&mut edit, input)?;
            json!({})
        }
        ProjectEditIntent::RetimeCaption(input) => {
            captions::retime(&mut edit, input)?;
            json!({})
        }
        ProjectEditIntent::MergeCaptions(input) => {
            captions::merge(&mut edit, input)?;
            json!({})
        }
        ProjectEditIntent::RemoveCaptions(input) => {
            captions::remove(&mut edit, input)?;
            json!({})
        }
        ProjectEditIntent::AddCaption(input) => {
            captions::add(&mut edit, input)?;
            json!({})
        }
        ProjectEditIntent::MoveCaptions(input) => {
            captions::move_cues(&mut edit, input)?;
            json!({})
        }
        ProjectEditIntent::UpdateSourceTimecode(input) => {
            source_timecode_edit::update(&mut edit, input)?;
            json!({})
        }
        ProjectEditIntent::UpdateAssetLabels(input) => {
            asset_label_edit::update(&mut edit, input)?;
            json!({})
        }
        ProjectEditIntent::UpdateAssetLog(input) => {
            asset_log_edit::update(&mut edit, &root, input)?;
            json!({})
        }
        ProjectEditIntent::Relink(input, candidate, candidate_record_sha256) => {
            input.validate()?;
            let review = relink::review(
                read,
                &relink::ReviewInput {
                    source_id: input.source_id.clone(),
                    candidate_asset_id: input.candidate_asset_id,
                    revision: read.header().revision,
                },
                &candidate,
                &candidate_record_sha256,
            )?;
            if review.review_sha256 != input.review_sha256 {
                return Err(DomainError::new(
                    "STALE_RELINK_REVIEW",
                    "The retained source, candidate or project changed. Review the relink again.",
                ));
            }
            let mut entity = edit.get(&input.source_id)?;
            entity.update(&json!({"asset_id":review.candidate_asset_id}))?;
            edit.set(entity)?;
            json!({"source_id":review.source_id,"asset_id":review.candidate_asset_id,"affected_clip_ids":review.affected_clip_ids})
        }
        ProjectEditIntent::JoinThroughEdit(input) => {
            let left = through_edit_tracks(read, &input.left_id)?;
            let mut right = through_edit_tracks(read, &input.right_id)?;
            if left.keys().ne(right.keys()) {
                return Err(through_edit_required());
            }
            if left.len() > MAX_CHANGES / 3 {
                return Err(limit(
                    "Through-edit join exceeds its track and clip change budget",
                ));
            }
            for (track, (mut entity, mut clip)) in left {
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
                clip.source_range.end = following.source_range.end;
                clip.duration = clip.source_range.duration()?;
                entity.update(&clip)?;
                edit.set(entity)?;
                edit.delete(&following_entity.id)?;
                edit.count(&track, -1)?;
            }
            json!({})
        }
        ProjectEditIntent::Roll(input) => {
            let boundary_error = || {
                DomainError::new(
                    "ROLL_BOUNDARY_REQUIRED",
                    "Select one adjacent clip pair on every linked track",
                )
            };
            let side = |seed| -> Result<BTreeMap<EntityId, (EntityEnvelope, Clip)>> {
                let selected = match input.link_policy {
                    LinkPolicy::Expand => expand_links(read, std::slice::from_ref(seed))?,
                };
                let mut tracks = BTreeMap::new();
                for entity in selected {
                    let clip = entity.payload::<Clip>("clip")?;
                    if tracks
                        .insert(clip.track_id.clone(), (entity, clip))
                        .is_some()
                    {
                        return Err(boundary_error());
                    }
                }
                Ok(tracks)
            };
            let left = side(&input.left_id)?;
            let mut right = side(&input.right_id)?;
            if left.keys().ne(right.keys()) {
                return Err(boundary_error());
            }
            if left.len() > MAX_CHANGES / 2 {
                return Err(limit("Roll exceeds the paired clip change budget"));
            }
            for (track, (mut left_entity, mut left_clip)) in left {
                let (mut right_entity, mut right_clip) =
                    right.remove(&track).ok_or_else(boundary_error)?;
                edit.clip_context(&left_clip)?;
                edit.clip_context(&right_clip)?;
                if left_clip.sequence_id != right_clip.sequence_id
                    || left_clip.end()? != right_clip.sequence_start
                {
                    return Err(boundary_error());
                }
                if input.delta == Rational::ZERO {
                    validate_unchanged(read, &[left_entity, right_entity])?;
                    continue;
                }
                left_clip.source_range.end = left_clip.source_range.end.checked_add(input.delta)?;
                left_clip.duration = left_clip.source_range.duration()?;
                right_clip.sequence_start = left_clip.end()?;
                right_clip.source_range.start =
                    right_clip.source_range.start.checked_add(input.delta)?;
                right_clip.duration = right_clip.source_range.duration()?;
                edit.clip_context(&left_clip)?;
                edit.clip_context(&right_clip)?;
                left_entity.update(&left_clip)?;
                right_entity.update(&right_clip)?;
                edit.set(left_entity)?;
                edit.set(right_entity)?;
            }
            json!({})
        }
        ProjectEditIntent::Slide(input) => {
            slide(&mut edit, input)?;
            json!({})
        }
        ProjectEditIntent::Trim(input) => {
            if input.head < Rational::ZERO || input.tail < Rational::ZERO {
                return Err(invalid("Trim head and tail must be nonnegative"));
            }
            if input.clip_ids.iter().collect::<BTreeSet<_>>().len() != input.clip_ids.len() {
                return Err(invalid("Duplicate clip IDs are not allowed"));
            }
            let selected = match input.link_policy {
                LinkPolicy::Expand => expand_links(read, &input.clip_ids)?,
            };
            if input.head == Rational::ZERO && input.tail == Rational::ZERO {
                validate_unchanged(read, &selected)?;
                return edit.finish(json!({}));
            }
            for mut entity in selected {
                let mut clip: Clip = entity.payload("clip")?;
                edit.clip_context(&clip)?;
                clip.sequence_start = clip.sequence_start.checked_add(input.head)?;
                clip.source_range.start = clip.source_range.start.checked_add(input.head)?;
                clip.source_range.end = clip.source_range.end.checked_sub(input.tail)?;
                clip.duration = clip.source_range.duration()?;
                edit.clip_context(&clip)?;
                entity.update(&clip)?;
                edit.set(entity)?;
            }
            json!({})
        }
        ProjectEditIntent::Slip(input) => {
            if input.clip_ids.iter().collect::<BTreeSet<_>>().len() != input.clip_ids.len() {
                return Err(invalid("Duplicate clip IDs are not allowed"));
            }
            let selected = match input.link_policy {
                LinkPolicy::Expand => expand_links(read, &input.clip_ids)?,
            };
            if input.delta == Rational::ZERO {
                validate_unchanged(read, &selected)?;
                return edit.finish(json!({}));
            }
            let magnitude = if input.delta < Rational::ZERO {
                Rational::ZERO.checked_sub(input.delta)?
            } else {
                input.delta
            };
            for mut entity in selected {
                let mut clip: Clip = entity.payload("clip")?;
                let track = edit.clip_context(&clip)?;
                grid_tick(magnitude, track.grid)?;
                clip.source_range.start = clip.source_range.start.checked_add(input.delta)?;
                clip.source_range.end = clip.source_range.end.checked_add(input.delta)?;
                entity.update(&clip)?;
                edit.set(entity)?;
            }
            json!({})
        }
        ProjectEditIntent::RemoveGap(input) => {
            input.range.validate()?;
            let tracks: BTreeSet<_> = input.track_ids.iter().collect();
            if !(1..=16).contains(&tracks.len()) || tracks.len() != input.track_ids.len() {
                return Err(invalid("Select one to sixteen distinct tracks"));
            }
            let sequence = edit.get(&input.sequence_id)?;
            sequence.semantics()?;
            if sequence.payload::<Sequence>("sequence")?.locked {
                return Err(DomainError::new("ENTITY_LOCKED", "The sequence is locked"));
            }
            let mut selected = BTreeSet::new();
            for track_id in tracks {
                let track_entity = edit.get(track_id)?;
                track_entity.semantics()?;
                let track: Track = track_entity.payload("track")?;
                if track.sequence_id != input.sequence_id
                    || track_entity.owner_id.as_ref() != Some(&input.sequence_id)
                {
                    return Err(invalid("Every selected track must belong to the sequence"));
                }
                if track.locked {
                    return Err(DomainError::new(
                        "ENTITY_LOCKED",
                        "A selected track is locked",
                    ));
                }
                grid_tick(input.range.start, track.grid)?;
                grid_tick(input.range.end, track.grid)?;
                for entity in read.following(
                    &input.sequence_id,
                    track_id,
                    input.range.start,
                    MAX_CHANGES - selected.len(),
                )? {
                    let clip: Clip = entity.payload("clip")?;
                    if clip.sequence_id != input.sequence_id || clip.track_id != *track_id {
                        return Err(DomainError::new(
                            "PROJECT_CORRUPT",
                            "The clip index differs from its timeline owner",
                        ));
                    }
                    if clip.sequence_start < input.range.end {
                        return Err(DomainError::new(
                            "GAP_NOT_EMPTY",
                            "A selected track contains material in the requested gap",
                        ));
                    }
                    if !selected.insert(entity.id) {
                        return Err(DomainError::new(
                            "PROJECT_CORRUPT",
                            "The clip index contains a repeated occurrence",
                        ));
                    }
                }
            }
            if selected.is_empty() {
                return edit.finish(json!({}));
            }
            let closure = expand_links(read, &selected.iter().cloned().collect::<Vec<_>>())?;
            if closure.iter().any(|entity| !selected.contains(&entity.id)) {
                return Err(DomainError::new(
                    "LINKED_TRACKS_REQUIRED",
                    "Every linked clip must be on a selected track at or after the end of the gap",
                ));
            }
            let duration = input.range.end.checked_sub(input.range.start)?;
            for mut entity in closure {
                let mut clip: Clip = entity.payload("clip")?;
                edit.clip_context(&clip)?;
                clip.sequence_start = clip.sequence_start.checked_sub(duration)?;
                entity.update(&clip)?;
                edit.set(entity)?;
            }
            json!({})
        }
        ProjectEditIntent::SetTrackEnabled(input) => {
            let mut entity = edit.get(&input.track_id)?;
            entity.semantics()?;
            let track: Track = entity.payload("track")?;
            let sequence = edit.get(&track.sequence_id)?;
            if entity.owner_id.as_ref() != Some(&sequence.id) {
                return Err(invalid("Track ownership differs from its sequence"));
            }
            if track.locked || sequence.payload::<Sequence>("sequence")?.locked {
                return Err(DomainError::new(
                    "ENTITY_LOCKED",
                    "Edit touches a locked track or sequence",
                ));
            }
            if entity.enabled != input.enabled {
                entity.enabled = input.enabled;
                edit.set(entity)?;
            }
            json!({})
        }
        ProjectEditIntent::SetTrackLocked(input) => {
            let mut entity = edit.get(&input.track_id)?;
            entity.semantics()?;
            let mut track: Track = entity.payload("track")?;
            let sequence = edit.get(&track.sequence_id)?;
            if entity.owner_id.as_ref() != Some(&sequence.id) {
                return Err(invalid("Track ownership differs from its sequence"));
            }
            if sequence.payload::<Sequence>("sequence")?.locked {
                return Err(DomainError::new("ENTITY_LOCKED", "The sequence is locked"));
            }
            if track.locked != input.locked {
                track.locked = input.locked;
                entity.update(&track)?;
                edit.set(entity)?;
            }
            json!({})
        }
        ProjectEditIntent::SetClipLocked(input) => {
            let selected = match input.link_policy {
                LinkPolicy::Expand => link_selection(read, &input.clip_ids, 1)?,
            };
            // Even an already-correct selection must pass the enclosing lock and semantic checks.
            check_affected_closure(read, &unchanged_patch(read, &selected)?, true)?;
            for mut entity in selected {
                if entity.payload::<Clip>("clip")?.locked != input.locked {
                    entity.update(&json!({"locked":input.locked}))?;
                    edit.set(entity)?;
                }
            }
            json!({})
        }
        ProjectEditIntent::ApplyPictureAttributes(input) => {
            edit.apply_picture_attributes(input, &mut ids)?
        }
        ProjectEditIntent::AddEffect(input) => edit.add_effect(input, &mut ids)?,
        ProjectEditIntent::UpdateEffect(input) => edit.update_effect(input)?,
        ProjectEditIntent::RemoveEffect(input) => edit.remove_effect(input)?,
        ProjectEditIntent::AddDip(input) => edit.add_dip(input, &mut ids)?,
        ProjectEditIntent::RemoveDip(input) => edit.remove_dip(input)?,
        ProjectEditIntent::SetClipGain(input) => clip_gain_edit::apply(&mut edit, input)?,
        ProjectEditIntent::SetTrackGain(input) => {
            validate_track_gain(input.gain_centidb)?;
            let mut entity = edit.get(&input.track_id)?;
            entity.semantics()?;
            let track: Track = entity.payload("track")?;
            if track.kind != TrackKind::Audio {
                return Err(invalid("Gain applies to an audio track"));
            }
            let sequence = edit.get(&track.sequence_id)?;
            if entity.owner_id.as_ref() != Some(&sequence.id) {
                return Err(invalid("Track ownership differs from its sequence"));
            }
            if track.locked || sequence.payload::<Sequence>("sequence")?.locked {
                return Err(DomainError::new(
                    "ENTITY_LOCKED",
                    "Edit touches a locked track or sequence",
                ));
            }
            if entity.track_gain_centidb()? != input.gain_centidb {
                entity.set_track_gain(input.gain_centidb)?;
                edit.set(entity)?;
            }
            json!({})
        }
        ProjectEditIntent::Remove(input) => {
            if input.mode != "lift" || input.link_policy != "expand" {
                return Err(invalid("Remove requires mode:lift and link_policy:expand"));
            }
            for entity in expand_links(read, &input.clip_ids)? {
                let clip: Clip = entity.payload("clip")?;
                edit.clip_context(&clip)?;
                edit.count(&clip.track_id, -1)?;
                edit.delete(&entity.id)?;
            }
            json!({})
        }
    };
    edit.finish(created)
}
