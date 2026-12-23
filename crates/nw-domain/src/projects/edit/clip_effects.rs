//! Reversible picture-stack edits use the ordinary project transaction.
use super::*;
use crate::projects::{
    clipboard::{ApplyPictureAttributes, CopyInput},
    effects::{
        AddInput, ClipEffect, MAX_EFFECTS, PictureEffect, RemoveInput, UpdateInput, encoded_alpha,
        single_curves,
    },
};

impl<R: ProjectRead> Edit<'_, R> {
    pub(super) fn effect_target(
        &self,
        clip_id: &EntityId,
    ) -> Result<(EntityEnvelope, Vec<ClipEffect>)> {
        let entity = self.get(clip_id)?;
        entity.semantics()?;
        let clip: Clip = entity.payload("clip")?;
        let track = self.clip_context(&clip)?;
        if track.kind != TrackKind::Video
            || !entity.enabled
            || entity.semantic_scope != "entity"
            || entity.owner_id.as_ref() != Some(&clip.track_id)
        {
            return Err(invalid("Picture effects require an enabled video clip"));
        }
        let stack = entity.clip_effects()?;
        Ok((entity, stack))
    }

    fn admit_effect_raster(&self, entity: &EntityEnvelope, effect: &PictureEffect) -> Result<()> {
        if effect.has_alpha_curve() {
            let clip: Clip = entity.payload("clip")?;
            let sequence: Sequence = self.get(&clip.sequence_id)?.payload("sequence")?;
            let source = self.get(&clip.source_id)?;
            source.semantics()?;
            if sequence.settings.composition.is_none()
                || !source.enabled
                || source.semantic_scope != "entity"
                || source.owner_id.as_ref() != Some(&self.read.header().root_bin_id)
                || !matches!(
                    source.payload::<SourceBinding>("source_binding")?,
                    SourceBinding::SolidColor { .. }
                )
            {
                return Err(DomainError::new(
                    "UNSUPPORTED_COMPOSITION",
                    "Alpha curves require an opted-in generated color",
                ));
            }
        }
        if let PictureEffect::BoxBlur {
            strength,
            bypass: false,
            ..
        } = effect
        {
            let clip: Clip = entity.payload("clip")?;
            let sequence: Sequence = self.get(&clip.sequence_id)?.payload("sequence")?;
            strength.validate_raster((sequence.settings.width, sequence.settings.height))?;
        }
        Ok(())
    }

    fn admit_translucent_stack(&self, entity: &EntityEnvelope, stack: &[ClipEffect]) -> Result<()> {
        if stack.is_empty() || single_curves(stack) {
            return Ok(());
        }
        let clip: Clip = entity.payload("clip")?;
        let sequence: Sequence = self.get(&clip.sequence_id)?.payload("sequence")?;
        if sequence.settings.composition.is_some()
            && let SourceBinding::SolidColor { rgba, .. } =
                self.get(&clip.source_id)?.payload("source_binding")?
            && encoded_alpha(rgba[3]).is_some()
        {
            return Err(DomainError::new(
                "UNSUPPORTED_COMPOSITION",
                "A translucent generated color supports only one Curves effect",
            ));
        }
        Ok(())
    }

    pub(super) fn apply_picture_attributes(
        &mut self,
        input: ApplyPictureAttributes,
        ids: &mut AllocatedIds,
    ) -> Result<serde_json::Value> {
        input.validate()?;
        let capture = capture_clipboard(
            self.read,
            CopyInput {
                sequence_id: input.source.sequence_id.clone(),
                revision: input.source.source_revision,
                clip_ids: input.source.clip_ids.clone(),
                link_policy: LinkPolicy::Expand,
            },
        )?;
        if capture != input.source {
            return Err(DomainError::new(
                "CLIPBOARD_CONFLICT",
                "Source clip or clipboard payload differs from the committed capture",
            ));
        }

        let source_entity = self.get(&capture.clip_ids[0])?;
        let source: Clip = source_entity.payload("clip")?;
        let source_track: Track = self.get(&source.track_id)?.payload("track")?;
        let (mut target_entity, mut target_stack) = self.effect_target(&input.target_clip_id)?;
        let target: Clip = target_entity.payload("clip")?;
        if !source_entity.enabled
            || source_track.kind != TrackKind::Video
            || source.sequence_id != target.sequence_id
        {
            return Err(invalid(
                "Picture attributes require enabled video clips in one sequence",
            ));
        }

        let source_stack = source_entity.clip_effects()?;
        let selected: Vec<_> = source_stack
            .into_iter()
            .filter(|item| input.effect_ids.contains(&item.id))
            .collect();
        if selected.len() != input.effect_ids.len() {
            return Err(DomainError::object_not_found());
        }
        if target_stack.len() + selected.len() > MAX_EFFECTS {
            return Err(limit(
                "Picture attribute paste would exceed the target clip's effect limit",
            ));
        }
        let matching_clock = source.source_id == target.source_id
            && source.source_range == target.source_range
            && source.rate == target.rate;
        for item in &selected {
            require_regular_effect(&item.effect)?;
            if !item.effect.enable_keys().is_empty() && !matching_clock {
                return Err(DomainError::new(
                    "EFFECT_CLOCK_MISMATCH",
                    "Keyed effects require the same source binding, range and rate",
                ));
            }
            self.admit_effect_raster(&target_entity, &item.effect)?;
        }
        let mut created = Vec::with_capacity(selected.len());
        let index = regular_count(&target_stack);
        for (offset, item) in selected.into_iter().enumerate() {
            let id = ids.next()?;
            created.push(id.clone());
            target_stack.insert(
                index + offset,
                ClipEffect {
                    id,
                    effect: item.effect,
                },
            );
        }
        self.admit_translucent_stack(&target_entity, &target_stack)?;
        target_entity.set_clip_effects(&target_stack)?;
        self.set(target_entity)?;
        Ok(json!({"effect_ids": created}))
    }

    pub(super) fn add_effect(
        &mut self,
        input: AddInput,
        ids: &mut AllocatedIds,
    ) -> Result<serde_json::Value> {
        require_regular_effect(&input.effect)?;
        let (mut entity, mut stack) = self.effect_target(&input.clip_id)?;
        self.admit_effect_raster(&entity, &input.effect)?;
        let id = ids.next()?;
        let index = regular_count(&stack);
        stack.insert(
            index,
            ClipEffect {
                id: id.clone(),
                effect: input.effect,
            },
        );
        self.admit_translucent_stack(&entity, &stack)?;
        entity.set_clip_effects(&stack)?;
        self.set(entity)?;
        Ok(json!({"effect_id":id}))
    }

    pub(super) fn update_effect(&mut self, input: UpdateInput) -> Result<serde_json::Value> {
        require_regular_effect(&input.effect)?;
        let (mut entity, mut stack) = self.effect_target(&input.clip_id)?;
        self.admit_effect_raster(&entity, &input.effect)?;
        let old_index = position(&stack, &input.effect_id)?;
        if stack[old_index].effect.capability_id() != input.effect.capability_id() {
            return Err(invalid("An effect update must keep the original processor"));
        }
        let index = input.index.unwrap_or(old_index);
        if index >= regular_count(&stack) {
            return Err(invalid(
                "Effect index must identify a position in this clip stack",
            ));
        }
        if index != old_index || stack[old_index].effect != input.effect {
            let mut item = stack.remove(old_index);
            item.effect = input.effect;
            stack.insert(index, item);
            self.admit_translucent_stack(&entity, &stack)?;
            entity.set_clip_effects(&stack)?;
            self.set(entity)?;
        } else {
            validate_unchanged(self.read, &[entity])?;
        }
        Ok(json!({"effect_id":input.effect_id}))
    }

    pub(super) fn remove_effect(&mut self, input: RemoveInput) -> Result<serde_json::Value> {
        let (mut entity, mut stack) = self.effect_target(&input.clip_id)?;
        let index = position(&stack, &input.effect_id)?;
        require_regular_effect(&stack[index].effect)?;
        stack.remove(index);
        entity.set_clip_effects(&stack)?;
        self.set(entity)?;
        Ok(json!({"effect_id":input.effect_id}))
    }
}

fn require_regular_effect(effect: &PictureEffect) -> Result<()> {
    if matches!(effect, PictureEffect::DipToBlack { .. }) {
        return Err(invalid(
            "Use a paired transition command for a dip to black",
        ));
    }
    Ok(())
}

fn regular_count(stack: &[ClipEffect]) -> usize {
    stack.len()
        - usize::from(
            stack
                .last()
                .is_some_and(|item| matches!(item.effect, PictureEffect::DipToBlack { .. })),
        )
}

fn position(stack: &[ClipEffect], effect: &EntityId) -> Result<usize> {
    stack
        .iter()
        .position(|item| &item.id == effect)
        .ok_or_else(DomainError::object_not_found)
}
