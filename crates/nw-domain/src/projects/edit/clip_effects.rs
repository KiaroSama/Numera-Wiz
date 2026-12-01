//! Reversible picture-stack edits use the ordinary project transaction.
use super::*;
use crate::projects::effects::{AddInput, ClipEffect, RemoveInput, UpdateInput};

impl<R: ProjectRead> Edit<'_, R> {
    fn effect_target(&self, clip_id: &EntityId) -> Result<(EntityEnvelope, Vec<ClipEffect>)> {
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

    pub(super) fn add_effect(
        &mut self,
        input: AddInput,
        ids: &mut AllocatedIds,
    ) -> Result<serde_json::Value> {
        let (mut entity, mut stack) = self.effect_target(&input.clip_id)?;
        let id = ids.next()?;
        stack.push(ClipEffect {
            id: id.clone(),
            effect: input.effect,
        });
        entity.set_clip_effects(&stack)?;
        self.set(entity)?;
        Ok(json!({"effect_id":id}))
    }

    pub(super) fn update_effect(&mut self, input: UpdateInput) -> Result<serde_json::Value> {
        let (mut entity, mut stack) = self.effect_target(&input.clip_id)?;
        let old_index = position(&stack, &input.effect_id)?;
        if stack[old_index].effect.capability_id() != input.effect.capability_id() {
            return Err(invalid("An effect update must keep the original processor"));
        }
        let index = input.index.unwrap_or(old_index);
        if index >= stack.len() {
            return Err(invalid(
                "Effect index must identify a position in this clip stack",
            ));
        }
        if index != old_index || stack[old_index].effect != input.effect {
            let mut item = stack.remove(old_index);
            item.effect = input.effect;
            stack.insert(index, item);
            entity.set_clip_effects(&stack)?;
            self.set(entity)?;
        } else {
            validate_unchanged(self.read, &[entity])?;
        }
        Ok(json!({"effect_id":input.effect_id}))
    }

    pub(super) fn remove_effect(&mut self, input: RemoveInput) -> Result<serde_json::Value> {
        let (mut entity, mut stack) = self.effect_target(&input.clip_id)?;
        stack.remove(position(&stack, &input.effect_id)?);
        entity.set_clip_effects(&stack)?;
        self.set(entity)?;
        Ok(json!({"effect_id":input.effect_id}))
    }
}

fn position(stack: &[ClipEffect], effect: &EntityId) -> Result<usize> {
    stack
        .iter()
        .position(|item| &item.id == effect)
        .ok_or_else(DomainError::object_not_found)
}
