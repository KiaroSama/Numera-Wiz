use super::*;
use crate::projects::clip_participation::{Enabled, Input};

pub(super) fn apply<R: ProjectRead>(edit: &mut Edit<'_, R>, input: Input) -> Result<()> {
    let requested = input.enabled;
    let LinkPolicy::Expand = input.link_policy;
    let selected = link_selection(edit.read, &input.checked_ids()?, 1)?;
    validate_unchanged(edit.read, &selected)?;
    for mut entity in selected {
        let enabled = match requested {
            Enabled::Set(value) => value,
            Enabled::Toggle(_) => !entity.enabled,
        };
        if enabled == entity.enabled {
            continue;
        }
        if entity
            .clip_effects()?
            .iter()
            .any(|node| matches!(&node.effect, effects::PictureEffect::DipToBlack { .. }))
        {
            return Err(DomainError::new(
                "TRANSITION_ATTACHED",
                "Remove the dip to black before changing the clip's contribution",
            ));
        }
        entity.enabled = enabled;
        edit.set(entity)?;
    }
    Ok(())
}
