//! Two clips own one transition. Insert and remove both arms in one project patch.
use super::*;
use crate::projects::{
    effects::{ClipEffect, PictureEffect},
    transitions::{AddDip, DipArm, DipSide, MAX_SIDE_FRAMES, RemoveDip},
};
use serde_json::Value;

fn dip(stack: &[ClipEffect]) -> Option<(&EntityId, &DipArm)> {
    let last = stack.last()?;
    match &last.effect {
        PictureEffect::DipToBlack { arm } => Some((&last.id, arm)),
        _ => None,
    }
}

fn detach_first() -> DomainError {
    DomainError::new(
        "TRANSITION_ATTACHED",
        "Remove the dip to black before changing either clip's placement or source interval",
    )
}

pub(super) fn keep_dip_geometry(before: &str, after: Option<&EntityEnvelope>) -> Result<()> {
    let old: EntityEnvelope =
        serde_json::from_str(before).map_err(|error| invalid(error.to_string()))?;
    if !old.clip_effects_codec() || dip(&old.clip_effects()?).is_none() {
        return Ok(());
    }
    let old_clip: Clip = old.payload("clip")?;
    let new_clip: Clip = after.ok_or_else(detach_first)?.payload("clip")?;
    if old_clip.sequence_id != new_clip.sequence_id
        || old_clip.track_id != new_clip.track_id
        || old_clip.source_id != new_clip.source_id
        || old_clip.occurrence_id != new_clip.occurrence_id
        || old_clip.source_range != new_clip.source_range
        || old_clip.sequence_start != new_clip.sequence_start
        || old_clip.duration != new_clip.duration
        || old_clip.rate != new_clip.rate
    {
        return Err(detach_first());
    }
    Ok(())
}

impl<R: ProjectRead> Edit<'_, R> {
    pub(super) fn add_dip(&mut self, input: AddDip, ids: &mut AllocatedIds) -> Result<Value> {
        let (mut outgoing, mut first) = self.effect_target(&input.outgoing_clip)?;
        let (mut incoming, mut second) = self.effect_target(&input.incoming_clip)?;
        let left: Clip = outgoing.payload("clip")?;
        let right: Clip = incoming.payload("clip")?;
        if left.track_id != right.track_id
            || left.end()? != right.sequence_start
            || dip(&first).is_some()
            || dip(&second).is_some()
        {
            return Err(invalid(
                "Select adjacent video clips on one enabled track without an attached dip",
            ));
        }
        let track = self.get(&left.track_id)?;
        if !track.enabled || !(1..=MAX_SIDE_FRAMES).contains(&input.frames_per_side) {
            return Err(invalid(
                "Dip needs an enabled track and 1 to 120 frames per side",
            ));
        }
        let sequence: Sequence = self.get(&left.sequence_id)?.payload("sequence")?;
        let rate = sequence.settings.frame_rate;
        let step = Rational::new(rate.denominator(), rate.numerator())?;
        let handle = step.checked_mul(Rational::new(i64::from(input.frames_per_side), 1)?)?;
        if left.duration < handle || right.duration <= handle {
            return Err(invalid(
                "Transition needs the authored outgoing handle and one full incoming endpoint frame",
            ));
        }
        let id = ids.next()?;
        for (stack, side, peer, anchor) in [
            (
                &mut first,
                DipSide::Outgoing,
                &incoming.id,
                left.source_range.end.checked_sub(handle)?,
            ),
            (
                &mut second,
                DipSide::Incoming,
                &outgoing.id,
                right.source_range.start,
            ),
        ] {
            stack.push(ClipEffect {
                id: id.clone(),
                effect: PictureEffect::DipToBlack {
                    arm: DipArm {
                        side,
                        peer_clip: peer.clone(),
                        source_anchor: anchor,
                        source_frame_step: step,
                        frames_per_side: input.frames_per_side,
                    },
                },
            });
        }
        outgoing.set_clip_effects(&first)?;
        incoming.set_clip_effects(&second)?;
        self.set(outgoing)?;
        self.set(incoming)?;
        Ok(json!({"transition_id":id}))
    }

    pub(super) fn remove_dip(&mut self, input: RemoveDip) -> Result<Value> {
        let (mut selected, mut stack) = self.effect_target(&input.clip_id)?;
        let (id, arm) = dip(&stack)
            .filter(|(id, _)| **id == input.transition_id)
            .ok_or_else(DomainError::object_not_found)?;
        let (mut peer, mut peer_stack) = self.effect_target(&arm.peer_clip)?;
        let (peer_id, peer_arm) =
            dip(&peer_stack).ok_or_else(|| invalid("The paired dip arm is missing"))?;
        if id != peer_id || peer_arm.peer_clip != selected.id || arm.side == peer_arm.side {
            return Err(invalid("The paired dip identity changed"));
        }
        stack.pop();
        peer_stack.pop();
        selected.set_clip_effects(&stack)?;
        peer.set_clip_effects(&peer_stack)?;
        self.set(selected)?;
        self.set(peer)?;
        Ok(json!({"transition_id":input.transition_id}))
    }
}
