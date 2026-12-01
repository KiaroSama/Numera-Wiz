//! Capture explicit timeline facts and clone a closed link graph in one edit.
use super::*;
use crate::projects::clipboard::{Capture, CopyInput, DuplicateInput, MAX_CLIPS, check_ids};
use crate::time::TimeRange;

struct CapturedSelection {
    entries: Vec<(EntityEnvelope, Clip)>,
    span: TimeRange,
    digest: String,
}

fn selection<R: ProjectRead>(
    read: &R,
    sequence_id: &EntityId,
    ids: &[EntityId],
) -> Result<CapturedSelection> {
    check_ids(ids)?;
    let sequence = read.entity(sequence_id)?;
    sequence.semantics()?;
    let _: Sequence = sequence.payload("sequence")?;
    let mut entities = expand_links(read, ids)?;
    if entities.len() > MAX_CLIPS {
        return Err(limit("Clipboard linked selection exceeds sixty-four clips"));
    }
    entities.sort_by(|left, right| left.id.cmp(&right.id));
    let mut entries = Vec::with_capacity(entities.len());
    let mut clip_bytes = Vec::with_capacity(entities.len());
    let mut bindings = BTreeMap::new();
    let mut start = None;
    let mut end = Rational::ZERO;
    for entity in entities {
        entity.semantics()?;
        let clip: Clip = entity.payload("clip")?;
        if clip.sequence_id != *sequence_id
            || entity.owner_id.as_ref() != Some(&clip.track_id)
            || clip.sequence_start < Rational::ZERO
            || clip.duration <= Rational::ZERO
        {
            return Err(invalid(
                "All clipboard clips must belong to the captured sequence",
            ));
        }
        let source = read.entity(&clip.source_id)?;
        source.semantics()?;
        let _: SourceBinding = source.payload("source_binding")?;
        let original = read
            .raw_entity(&source.id)?
            .ok_or_else(DomainError::object_not_found)?;
        bindings.insert(source.id, hash(original.as_bytes()));
        let raw = read
            .raw_entity(&entity.id)?
            .ok_or_else(DomainError::object_not_found)?;
        clip_bytes.push((entity.id.clone(), hash(raw.as_bytes())));
        start = Some(start.map_or(clip.sequence_start, |time: Rational| {
            time.min(clip.sequence_start)
        }));
        end = end.max(clip.end()?);
        entries.push((entity, clip));
    }
    let span = TimeRange {
        start: start.ok_or_else(|| invalid("Select a clipboard clip"))?,
        end,
    };
    span.validate()?;
    let bytes = serde_json::to_vec(&(1u8, &read.header().id, sequence_id, clip_bytes, bindings))
        .map_err(|error| invalid(error.to_string()))?;
    Ok(CapturedSelection {
        entries,
        span,
        digest: hash(&bytes),
    })
}

pub fn capture_clipboard<R: ProjectRead>(read: &R, input: CopyInput) -> Result<Capture> {
    if read.header().revision != input.revision {
        return Err(DomainError::new(
            "STALE_REVISION",
            "The project revision changed before copying",
        ));
    }
    let captured = match input.link_policy {
        LinkPolicy::Expand => selection(read, &input.sequence_id, &input.clip_ids)?,
    };
    Ok(Capture {
        schema_version: 1,
        project_id: read.header().id.clone(),
        sequence_id: input.sequence_id,
        source_revision: input.revision,
        clip_ids: input.clip_ids,
        linked_clip_ids: captured
            .entries
            .into_iter()
            .map(|(entity, _)| entity.id)
            .collect(),
        timeline_span: captured.span,
        clipboard_digest: captured.digest,
    })
}

impl<R: ProjectRead> Edit<'_, R> {
    pub(super) fn duplicate_clips(
        &mut self,
        input: DuplicateInput,
        ids: &mut AllocatedIds,
    ) -> Result<serde_json::Value> {
        input.validate()?;
        let captured = match input.link_policy {
            LinkPolicy::Expand => selection(self.read, &input.sequence_id, &input.clip_ids),
        }
        .map_err(|error| {
            if input.clipboard_digest.is_some() && error.code == "OBJECT_NOT_FOUND" {
                stale_clipboard()
            } else {
                error
            }
        })?;
        if input
            .clipboard_digest
            .as_deref()
            .is_some_and(|digest| digest != captured.digest.as_str())
        {
            return Err(stale_clipboard());
        }
        let delta = input.sequence_start.checked_sub(captured.span.start)?;
        let primary_source = &input.clip_ids[0];
        let primary_track = captured
            .entries
            .iter()
            .find(|(entity, _)| &entity.id == primary_source)
            .map(|(_, clip)| clip.track_id.clone())
            .ok_or_else(DomainError::object_not_found)?;
        let mut mapping = BTreeMap::new();
        for (entity, clip) in &captured.entries {
            self.clip_context(clip)?;
            mapping.insert(entity.id.clone(), ids.next()?);
        }

        let mut groups = BTreeMap::new();
        let primary = mapping
            .get(primary_source)
            .cloned()
            .ok_or_else(DomainError::object_not_found)?;
        let mut copies = vec![primary.clone()];
        for (mut entity, mut clip) in captured.entries {
            let copy = mapping
                .get(&entity.id)
                .cloned()
                .ok_or_else(DomainError::object_not_found)?;
            if copy != primary {
                copies.push(copy.clone());
            }
            entity.id = copy;
            clip.occurrence_id = ids.next()?;
            clip.sequence_start = clip.sequence_start.checked_add(delta)?;
            if let Some(original) = clip.link_group_id {
                let group = match groups.entry(original) {
                    std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        let id = ids.next()?;
                        validate_link_group_candidate(self.read, &id)?;
                        entry.insert(id)
                    }
                };
                clip.link_group_id = Some(group.clone());
            }
            for reference in &mut entity.references {
                if reference.role == "link" {
                    reference.target = mapping
                        .get(&reference.target)
                        .cloned()
                        .ok_or_else(|| invalid("Clipboard cannot retain links outside its copy"))?;
                }
            }
            self.clip_context(&clip)?;
            entity.update(&clip)?;
            self.count(&clip.track_id, 1)?;
            self.insert(entity)?;
        }
        Ok(json!({"clip_ids":copies,"primary_track_id":primary_track}))
    }
}
fn stale_clipboard() -> DomainError {
    DomainError::new(
        "STALE_CLIPBOARD",
        "Copied clips or their bound sources changed. Copy the selection again.",
    )
}
