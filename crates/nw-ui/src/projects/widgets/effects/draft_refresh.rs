//! Reconcile the unsent draft when the owner publishes a captured group.

use super::{EffectDraft, Group, video_clip};

pub(in crate::projects) const EFFECT_DRAFT_CLOSED: &str =
    "The picture effect changed or was removed. Its draft was closed.";

pub(in crate::projects) fn reconcile_effect_draft(
    slot: &mut Option<EffectDraft>,
    group: &Group,
) -> bool {
    let Some(draft) = slot.as_mut() else {
        return false;
    };
    if group.key.project != draft.project
        || !video_clip(group).is_some_and(|(id, _)| id == draft.clip)
    {
        *slot = None;
        return false;
    }
    match group
        .picture_effects
        .iter()
        .find(|item| item.id == draft.id)
    {
        Some(current) if current.effect == draft.baseline => false,
        Some(current) if draft.item().is_ok_and(|proposed| proposed == *current) => {
            draft.baseline = current.effect.clone();
            false
        }
        _ => {
            *slot = None;
            true
        }
    }
}
