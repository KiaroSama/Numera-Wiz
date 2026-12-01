//! Pure bounded resolvers over indexed project facts; no service or filesystem authority here.
use super::*;
use crate::interchange::CutTrack;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
#[path = "edit/asset_labels.rs"]
mod asset_label_edit;
#[path = "edit/asset_log.rs"]
mod asset_log_edit;
mod clipboard;
pub use clipboard::capture_clipboard;
mod captions;
mod clip_effects;
mod dip_to_black;
mod scene_apply;
mod source_patch;
#[path = "edit/source_timecode.rs"]
mod source_timecode_edit;

pub trait ProjectRead {
    fn header(&self) -> &ProjectHeader;
    fn raw_entity(&self, id: &EntityId) -> Result<Option<String>>;
    fn has_dependency_target(&self, id: &EntityId) -> Result<bool>;
    fn dependents(&self, id: &EntityId, limit: usize) -> Result<Vec<EntityId>>;
    fn intersecting(
        &self,
        sequence: &EntityId,
        track: &EntityId,
        start: Rational,
        end: Rational,
        limit: usize,
    ) -> Result<Vec<EntityEnvelope>>;
    fn following(
        &self,
        sequence: &EntityId,
        track: &EntityId,
        from: Rational,
        limit: usize,
    ) -> Result<Vec<EntityEnvelope>>;
    fn entity(&self, id: &EntityId) -> Result<EntityEnvelope> {
        let raw = self
            .raw_entity(id)?
            .ok_or_else(DomainError::object_not_found)?;
        let entity: EntityEnvelope =
            serde_json::from_str(&raw).map_err(|e| invalid(e.to_string()))?;
        if entity.id != *id || entity.project_id != self.header().id {
            return Err(DomainError::new(
                "PROJECT_CORRUPT",
                "Entity key identity differs",
            ));
        }
        entity.validate()?;
        Ok(entity)
    }
}
pub enum ProjectEditIntent {
    Sequence(SequenceInput),
    CreateBin(CreateBinInput),
    RenameBin(RenameBinInput),
    Marker(SequenceMarkerInput),
    UpdateMarker(UpdateMarkerInput),
    RemoveMarker(SequenceMarkerTarget),
    Place(Box<PlaceInput>, SourceBinding),
    PlacePatched(PlacePatchedInput, Vec<SourceBinding>),
    ImportCuts {
        target: CutTrack,
        document_sha256: String,
        placements: Vec<(PlaceInput, SourceBinding)>,
    },
    Move(MoveInput),
    Duplicate(super::clipboard::DuplicateInput),
    Link(LinkInput),
    Unlink(UnlinkInput),
    SetClipLocked(SetClipLockedInput),
    Split(SplitInput),
    ApplyScenes(crate::scene_analysis::Mode, EntityId, Vec<Rational>),
    PlaceSceneSubclip(crate::scene_analysis::PlaceSubclip),
    UpdateNotes(notes::UpdateInput),
    UpdateCaptions(super::captions::UpdateInput),
    SplitCaption(super::captions::SplitInput),
    RetimeCaption(super::captions::RetimeInput),
    MergeCaptions(super::captions::MergeInput),
    RemoveCaptions(super::captions::RemoveInput),
    AddCaption(super::captions::AddInput),
    MoveCaptions(super::captions::MoveInput),
    UpdateAssetLog(super::asset_log::UpdateInput),
    UpdateAssetLabels(super::asset_labels::UpdateInput),
    UpdateSourceTimecode(super::source_timecode::UpdateInput),
    Relink(relink::ApplyInput, SourceBinding, String),
    JoinThroughEdit(JoinThroughEditInput),
    Roll(RollInput),
    Slide(SlideInput),
    Trim(TrimInput),
    Slip(SlipInput),
    RemoveGap(RemoveGapInput),
    SetTrackEnabled(SetTrackEnabledInput),
    SetTrackLocked(SetTrackLockedInput),
    SetTrackGain(SetTrackGainInput),
    AddEffect(effects::AddInput),
    UpdateEffect(effects::UpdateInput),
    RemoveEffect(effects::RemoveInput),
    AddDip(transitions::AddDip),
    RemoveDip(transitions::RemoveDip),
    Remove(RemoveInput),
}
pub struct AllocatedIds(pub VecDeque<EntityId>);
impl AllocatedIds {
    fn next(&mut self) -> Result<EntityId> {
        self.0
            .pop_front()
            .ok_or_else(|| limit("Allocated edit ID budget exceeded"))
    }
}
struct Edit<'a, R: ProjectRead> {
    read: &'a R,
    changes: BTreeMap<EntityId, EntityChange>,
    sources: Vec<SourceBinding>,
}
impl<R: ProjectRead> Edit<'_, R> {
    fn get(&self, id: &EntityId) -> Result<EntityEnvelope> {
        if let Some(change) = self.changes.get(id) {
            return change
                .after
                .as_ref()
                .ok_or_else(DomainError::object_not_found)
                .and_then(|raw| serde_json::from_str(raw).map_err(|e| invalid(e.to_string())));
        }
        self.read.entity(id)
    }
    fn insert(&mut self, entity: EntityEnvelope) -> Result<()> {
        if self.changes.contains_key(&entity.id) || self.read.raw_entity(&entity.id)?.is_some() {
            return Err(DomainError::new(
                "OBJECT_CONFLICT",
                "Allocated entity ID is already present",
            ));
        }
        self.set(entity)
    }
    fn set(&mut self, entity: EntityEnvelope) -> Result<()> {
        let before = match self.changes.get(&entity.id) {
            Some(c) => c.before.clone(),
            None => self.read.raw_entity(&entity.id)?,
        };
        if entity.kind == "clip"
            && let Some(previous) = &before
        {
            dip_to_black::keep_dip_geometry(previous, Some(&entity))?;
        }
        let after = Some(entity.bytes()?);
        if before == after {
            self.changes.remove(&entity.id);
        } else {
            self.changes.insert(
                entity.id.clone(),
                EntityChange {
                    id: entity.id.clone(),
                    before,
                    after,
                },
            );
        }
        if self.changes.len() > MAX_CHANGES {
            return Err(limit("Edit closure exceeds 128 changes"));
        }
        Ok(())
    }
    fn delete(&mut self, id: &EntityId) -> Result<()> {
        let before = self
            .read
            .raw_entity(id)?
            .ok_or_else(DomainError::object_not_found)?;
        dip_to_black::keep_dip_geometry(&before, None)?;
        self.changes.insert(
            id.clone(),
            EntityChange {
                id: id.clone(),
                before: Some(before),
                after: None,
            },
        );
        Ok(())
    }
    fn count(&mut self, id: &EntityId, delta: i32) -> Result<()> {
        let mut entity = self.get(id)?;
        if entity.kind == "bin" {
            let mut b: Bin = entity.payload("bin")?;
            b.member_count = change_count(b.member_count, delta)?;
            entity.update(&b)?;
        } else {
            let mut t: Track = entity.payload("track")?;
            t.clip_count = change_count(t.clip_count, delta)?;
            entity.update(&t)?;
        }
        self.set(entity)
    }
    fn clip_context(&self, clip: &Clip) -> Result<Track> {
        let sequence: Sequence = self.get(&clip.sequence_id)?.payload("sequence")?;
        let track: Track = self.get(&clip.track_id)?.payload("track")?;
        if sequence.locked || track.locked || clip.locked {
            return Err(DomainError::new(
                "ENTITY_LOCKED",
                "Edit touches a locked clip, track or sequence",
            ));
        }
        if track.sequence_id != clip.sequence_id
            || clip.rate != Rational::new(1, 1)?
            || clip.duration != clip.source_range.duration()?
        {
            return Err(invalid(
                "Clip must use unit forward source mapping in its containing sequence",
            ));
        }
        grid_tick(clip.sequence_start, track.grid)?;
        grid_tick(clip.end()?, track.grid)?;
        let source_entity = self.get(&clip.source_id)?;
        source_entity.semantics()?;
        let source: SourceBinding = source_entity.payload("source_binding")?;
        source_valid(&source, &clip.source_range, track.kind)?;
        Ok(track)
    }
    fn place(
        &mut self,
        input: PlaceInput,
        source: SourceBinding,
        root: &EntityId,
        ids: &mut AllocatedIds,
    ) -> Result<(EntityId, EntityId)> {
        if input.collision != "reject" {
            return Err(invalid("Only collision:reject is supported"));
        }
        let duration = input.source_range.duration()?;
        let source_id = ids.next()?;
        let clip_id = ids.next()?;
        let clip = Clip {
            sequence_id: input.sequence_id,
            track_id: input.track_id,
            source_id: source_id.clone(),
            occurrence_id: ids.next()?,
            source_range: input.source_range,
            sequence_start: input.sequence_start,
            duration,
            rate: Rational::new(1, 1)?,
            link_group_id: None,
            locked: false,
        };
        let source_label = match &source {
            SourceBinding::SolidColor { .. } => "Solid color".to_owned(),
            SourceBinding::Registered { .. } => "Registered source".to_owned(),
        };
        self.insert(EntityEnvelope::new(
            &self.read.header().id,
            source_id.clone(),
            "source_binding",
            Some(root.clone()),
            source_label,
            &source,
        )?)?;
        self.insert_occurrence(clip_id.clone(), &clip)?;
        self.count(root, 1)?;
        self.sources.push(source);
        Ok((source_id, clip_id))
    }
    fn insert_occurrence(&mut self, id: EntityId, clip: &Clip) -> Result<()> {
        self.clip_context(clip)?;
        let mut entity = EntityEnvelope::new(
            &self.read.header().id,
            id,
            "clip",
            Some(clip.track_id.clone()),
            "Clip".into(),
            clip,
        )?;
        entity.references.push(EntityReference {
            role: "source".into(),
            target: clip.source_id.clone(),
        });
        self.count(&clip.track_id, 1)?;
        self.insert(entity)
    }
    fn finish(self, created: serde_json::Value) -> Result<ResolvedEdit> {
        let forward = ProjectPatch {
            changes: self.changes.into_values().collect(),
        };
        forward.validate()?;
        check_compatibility(self.read, &forward)?;
        validate_patch_clips(self.read, &forward)?;
        let changed_ids = forward.changes.iter().map(|c| c.id.clone()).collect();
        Ok(ResolvedEdit {
            base_revision: self.read.header().revision,
            inverse: forward.inverse(),
            forward,
            changed_ids,
            created,
            source_requirements: self.sources,
            compatibility_report: "supported_affected_closure".into(),
        })
    }
}
fn change_count(value: usize, delta: i32) -> Result<usize> {
    value
        .checked_add_signed(delta as isize)
        .ok_or_else(|| DomainError::new("PROJECT_CORRUPT", "Container count overflow/underflow"))
}
pub fn source_valid(source: &SourceBinding, span: &SourceSpan, kind: TrackKind) -> Result<()> {
    span.duration()?;
    match source {
        SourceBinding::SolidColor { rgba, duration } => {
            if kind != TrackKind::Video
                || rgba
                    .iter()
                    .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
                || *duration <= Rational::ZERO
                || span.start < Rational::ZERO
                || span.end > *duration
            {
                return Err(invalid(
                    "Solid color requires finite normalized RGBA, video track and a contained positive source range",
                ));
            }
        }
        SourceBinding::Registered { media_kind, .. } if *media_kind != kind => {
            return Err(invalid("Source stream media kind differs from the track"));
        }
        SourceBinding::Registered {
            scene_range: Some(range),
            ..
        } => {
            range.duration()?;
            if span.start < range.start || span.end > range.end {
                return Err(invalid(
                    "Occurrence extends past the retained scene subclip",
                ));
            }
        }
        _ => {}
    }
    Ok(())
}
fn expand_links<R: ProjectRead>(read: &R, ids: &[EntityId]) -> Result<Vec<EntityEnvelope>> {
    if ids.is_empty() || ids.len() > MAX_CHANGES {
        return Err(limit("Select 1-128 clips"));
    }
    let mut pending: VecDeque<_> = ids.iter().cloned().collect();
    let mut seen = BTreeSet::new();
    let mut clips = Vec::new();
    while let Some(id) = pending.pop_front() {
        if !seen.insert(id.clone()) {
            continue;
        }
        if seen.len() > MAX_CHANGES {
            return Err(limit("Linked edit exceeds 128 clips"));
        }
        let entity = read.entity(&id)?;
        let clip: Clip = entity.payload("clip")?;
        if let Some(group) = &clip.link_group_id {
            pending.extend(read.dependents(group, MAX_CLOSURE)?);
        }
        pending.extend(
            entity
                .references
                .iter()
                .filter(|r| r.role == "link")
                .map(|r| r.target.clone()),
        );
        for dependent in read.dependents(&id, MAX_CLOSURE)? {
            let linked = read.entity(&dependent)?;
            if linked.kind == "clip"
                && linked
                    .references
                    .iter()
                    .any(|r| r.role == "link" && r.target == id)
            {
                pending.push_back(dependent);
            }
        }
        clips.push(entity);
    }
    Ok(clips)
}
// New topology authoring is stricter than the frozen legacy edit expansion.
fn link_selection<R: ProjectRead>(
    read: &R,
    ids: &[EntityId],
    minimum: usize,
) -> Result<Vec<EntityEnvelope>> {
    if ids.is_empty() {
        return Err(invalid("Select at least one clip"));
    }
    if ids.len() > MAX_CHANGES {
        return Err(limit("Select at most 128 clips"));
    }
    if ids.iter().collect::<BTreeSet<_>>().len() != ids.len() {
        return Err(invalid("Duplicate clip IDs are not allowed"));
    }
    let mut pending: VecDeque<_> = ids.iter().cloned().collect();
    let mut selected = BTreeMap::new();
    while let Some(id) = pending.pop_front() {
        if selected.contains_key(&id) {
            continue;
        }
        if selected.len() >= MAX_CHANGES {
            return Err(limit("Linked edit exceeds 128 clips"));
        }
        let entity = read.entity(&id)?;
        entity.semantics()?;
        if entity.known() && entity.kind != "clip" {
            return Err(invalid("Link relations require clips"));
        }
        let clip: Clip = entity.payload("clip")?;
        if let Some(group) = &clip.link_group_id {
            for dependent in read.dependents(group, MAX_CLOSURE)? {
                let member = read.entity(&dependent)?;
                member.semantics()?;
                // The dependency namespace also holds semantic_input and explicit link rows.
                if member.known()
                    && member.kind == "clip"
                    && member.payload::<Clip>("clip")?.link_group_id.as_ref() == Some(group)
                {
                    pending.push_back(dependent);
                }
            }
        }
        for reference in entity
            .references
            .iter()
            .filter(|reference| reference.role == "link")
        {
            let target = read.entity(&reference.target)?;
            target.semantics()?;
            if target.known() && target.kind != "clip" {
                return Err(invalid("Link relations require clips"));
            }
            target.payload::<Clip>("clip")?;
            pending.push_back(reference.target.clone());
        }
        for dependent in read.dependents(&id, MAX_CLOSURE)? {
            let incoming = read.entity(&dependent)?;
            incoming.semantics()?;
            if incoming
                .references
                .iter()
                .any(|reference| reference.role == "link" && reference.target == id)
            {
                if incoming.known() && incoming.kind != "clip" {
                    return Err(invalid("Link relations require clips"));
                }
                incoming.payload::<Clip>("clip")?;
                pending.push_back(dependent);
            }
        }
        selected.insert(id, entity);
    }
    if selected.len() < minimum {
        return Err(invalid("Link requires at least two resolved clips"));
    }
    let mut sequence = None;
    for entity in selected.values() {
        let clip: Clip = entity.payload("clip")?;
        if sequence.as_ref().is_some_and(|id| id != &clip.sequence_id) {
            return Err(invalid("Linked clips must belong to the same sequence"));
        }
        sequence = Some(clip.sequence_id);
    }
    Ok(selected.into_values().collect())
}
fn validate_link_group_candidate<R: ProjectRead>(read: &R, candidate: &EntityId) -> Result<()> {
    if read.raw_entity(candidate)?.is_some() || read.has_dependency_target(candidate)? {
        return Err(DomainError::new(
            "OBJECT_CONFLICT",
            "Allocated link group ID is already present",
        ));
    }
    Ok(())
}
fn through_edit_required() -> DomainError {
    DomainError::new(
        "THROUGH_EDIT_REQUIRED",
        "Select adjacent halves of the same original source on every linked track",
    )
}

fn slide_boundaries_required() -> DomainError {
    DomainError::new(
        "SLIDE_BOUNDARIES_REQUIRED",
        "Select a clip and its two adjacent neighbors, with a complete linked triplet on every affected track",
    )
}

fn slide<R: ProjectRead>(edit: &mut Edit<'_, R>, input: SlideInput) -> Result<()> {
    let read = edit.read;
    let anchor: Clip = read.entity(&input.clip_id)?.payload("clip")?;
    let side = |seed: &EntityId| -> Result<BTreeMap<EntityId, (EntityEnvelope, Clip)>> {
        let mut tracks = BTreeMap::new();
        let selected = match input.link_policy {
            LinkPolicy::Expand => link_selection(read, std::slice::from_ref(seed), 1)?,
        };
        for entity in selected {
            let clip: Clip = entity.payload("clip")?;
            if tracks
                .insert(clip.track_id.clone(), (entity, clip))
                .is_some()
            {
                return Err(slide_boundaries_required());
            }
        }
        if tracks
            .get(&anchor.track_id)
            .is_none_or(|(entity, _)| entity.id != *seed)
        {
            return Err(slide_boundaries_required());
        }
        Ok(tracks)
    };
    let left = side(&input.left_id)?;
    let mut middle = side(&input.clip_id)?;
    let mut right = side(&input.right_id)?;
    if left.keys().ne(middle.keys()) || left.keys().ne(right.keys()) {
        return Err(slide_boundaries_required());
    }
    if left.len() > MAX_CHANGES / 3 {
        return Err(limit("Slide exceeds its clip change budget"));
    }
    let mut unchanged = Vec::new();
    for (track, (mut left_entity, mut left)) in left {
        let (mut middle_entity, middle) = middle
            .remove(&track)
            .ok_or_else(slide_boundaries_required)?;
        let (mut right_entity, mut right) =
            right.remove(&track).ok_or_else(slide_boundaries_required)?;
        if left.sequence_id != middle.sequence_id
            || right.sequence_id != middle.sequence_id
            || left.end()? != middle.sequence_start
            || middle.end()? != right.sequence_start
        {
            return Err(slide_boundaries_required());
        }
        edit.clip_context(&left)?;
        edit.clip_context(&middle)?;
        edit.clip_context(&right)?;
        if input.delta == Rational::ZERO {
            unchanged.extend([left_entity, middle_entity, right_entity]);
            continue;
        }
        left.source_range.end = left.source_range.end.checked_add(input.delta)?;
        left.duration = left.source_range.duration()?;
        let middle_start = middle.sequence_start.checked_add(input.delta)?;
        right.sequence_start = right.sequence_start.checked_add(input.delta)?;
        right.source_range.start = right.source_range.start.checked_add(input.delta)?;
        right.duration = right.source_range.duration()?;
        left_entity.update(&json!({
            "source_range":left.source_range,"duration":left.duration
        }))?;
        middle_entity.update(&json!({"sequence_start":middle_start}))?;
        right_entity.update(&json!({
            "sequence_start":right.sequence_start,"source_range":right.source_range,"duration":right.duration
        }))?;
        edit.set(left_entity)?;
        edit.set(middle_entity)?;
        edit.set(right_entity)?;
    }
    if input.delta == Rational::ZERO {
        validate_unchanged(read, &unchanged)?;
    }
    Ok(())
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
        if entity
            .extensions
            .keys()
            .any(|key| key != effects::CLIP_EFFECTS_EXTENSION)
            || entity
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

fn writable_marker_sequence<R: ProjectRead>(
    edit: &Edit<'_, R>,
    sequence_id: &EntityId,
) -> Result<Sequence> {
    let sequence = edit.get(sequence_id)?;
    sequence.semantics()?;
    let sequence = sequence.payload::<Sequence>("sequence")?;
    if sequence.locked {
        return Err(DomainError::new(
            "ENTITY_LOCKED",
            "Sequence marker owner is locked",
        ));
    }
    Ok(sequence)
}

fn marker_record<R: ProjectRead>(
    edit: &Edit<'_, R>,
    target: &SequenceMarkerTarget,
) -> Result<(EntityEnvelope, SequenceMarker)> {
    let entity = edit.get(&target.marker_id)?;
    let marker = entity.payload("sequence_marker")?;
    if entity.owner_id.as_ref() != Some(&target.sequence_id)
        || entity.semantic_scope != "annotation"
    {
        return Err(DomainError::object_not_found());
    }
    Ok((entity, marker))
}

fn insert_marker<R: ProjectRead>(
    edit: &mut Edit<'_, R>,
    ids: &mut AllocatedIds,
    input: SequenceMarkerInput,
) -> Result<EntityId> {
    let sequence = writable_marker_sequence(edit, &input.sequence_id)?;
    let marker = SequenceMarker {
        at: input.at,
        length: input.length,
        color: input.color,
        kind: input.kind,
        comment: input.comment.filter(|text| !text.is_empty()),
    };
    marker.position_on(sequence.settings.frame_rate)?;
    let marker_id = ids.next()?;
    let mut entity = EntityEnvelope::new(
        &edit.read.header().id,
        marker_id.clone(),
        "sequence_marker",
        Some(input.sequence_id),
        input.name,
        &marker,
    )?;
    entity.semantic_scope = "annotation".into();
    edit.insert(entity)?;
    Ok(marker_id)
}

fn split_at<R: ProjectRead>(
    edit: &mut Edit<'_, R>,
    ids: &mut AllocatedIds,
    clip_id: &EntityId,
    at: Rational,
) -> Result<Vec<EntityId>> {
    let mut right_ids = Vec::new();
    let mut right_entities = Vec::new();
    let mut right_mapping = BTreeMap::new();
    let mut right_groups: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    for seed in expand_links(edit.read, std::slice::from_ref(clip_id))? {
        let mut entity = edit.get(&seed.id)?;
        let mut left: Clip = entity.payload("clip")?;
        let track = edit.clip_context(&left)?;
        grid_tick(at, track.grid)?;
        if at <= left.sequence_start || at >= left.end()? {
            return Err(invalid("Split must be interior to every linked clip"));
        }
        let cut = at.checked_sub(left.sequence_start)?;
        let mut right = left.clone();
        right.sequence_start = at;
        right.source_range.start = left.source_range.start.checked_add(cut)?;
        right.duration = left.duration.checked_sub(cut)?;
        right.occurrence_id = ids.next()?;
        if let Some(group) = &left.link_group_id {
            let right_group = match right_groups.get(group) {
                Some(id) => id.clone(),
                None => {
                    let id = ids.next()?;
                    validate_link_group_candidate(edit.read, &id)?;
                    right_groups.insert(group.clone(), id.clone());
                    id
                }
            };
            right.link_group_id = Some(right_group);
        }
        left.source_range.end = right.source_range.start;
        left.duration = cut;
        entity.update(&left)?;
        edit.set(entity.clone())?;
        let left_id = entity.id.clone();
        entity.id = ids.next()?;
        entity.update(&right)?;
        right_mapping.insert(left_id, entity.id.clone());
        right_ids.push(entity.id.clone());
        right_entities.push(entity);
        edit.count(&left.track_id, 1)?;
    }
    for mut entity in right_entities {
        for reference in &mut entity.references {
            if reference.role == "link" {
                reference.target =
                    right_mapping
                        .get(&reference.target)
                        .cloned()
                        .ok_or_else(|| {
                            invalid("Split cannot retain a link outside its complete right closure")
                        })?;
            }
        }
        edit.insert(entity)?;
    }
    Ok(right_ids)
}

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
        ProjectEditIntent::AddEffect(input) => edit.add_effect(input, &mut ids)?,
        ProjectEditIntent::UpdateEffect(input) => edit.update_effect(input)?,
        ProjectEditIntent::RemoveEffect(input) => edit.remove_effect(input)?,
        ProjectEditIntent::AddDip(input) => edit.add_dip(input, &mut ids)?,
        ProjectEditIntent::RemoveDip(input) => edit.remove_dip(input)?,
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
// Validate a semantic no-op against the same complete closure without rewriting its bytes.
fn validate_unchanged<R: ProjectRead>(read: &R, selected: &[EntityEnvelope]) -> Result<()> {
    let patch = unchanged_patch(read, selected)?;
    check_compatibility(read, &patch)?;
    validate_patch_clips(read, &patch)
}

fn unchanged_patch<R: ProjectRead>(read: &R, selected: &[EntityEnvelope]) -> Result<ProjectPatch> {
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

fn check_affected_closure<R: ProjectRead>(
    read: &R,
    patch: &ProjectPatch,
    allow_clip_locks: bool,
) -> Result<()> {
    let lock_transition = track_lock_transition(patch)?;
    let mut queue: VecDeque<_> = patch.changes.iter().map(|c| c.id.clone()).collect();
    queue.push_back(read.header().root_bin_id.clone());
    let mut seen = BTreeSet::new();
    while let Some(id) = queue.pop_front() {
        if !seen.insert(id.clone()) {
            continue;
        }
        if seen.len() > MAX_CLOSURE {
            return Err(limit("Affected semantic closure exceeds 256 entities"));
        }
        let images = if let Some(change) = patch.changes.iter().find(|c| c.id == id) {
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
                edit.clip_context(&clip)?;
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
