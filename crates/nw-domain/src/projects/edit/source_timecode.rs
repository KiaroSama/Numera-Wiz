//! Change only the selected source binding's reversible timecode annotation.
use super::*;
use crate::projects::source_timecode::{UpdateInput, read_interpretation, write_interpretation};

pub(super) fn update<R: ProjectRead>(edit: &mut Edit<'_, R>, input: UpdateInput) -> Result<()> {
    let interpretation = input.interpretation()?;
    let mut entity = edit.get(&input.source_binding_id)?;
    entity.semantics()?;
    let SourceBinding::Registered {
        asset_id,
        media_kind: TrackKind::Video,
        ..
    } = entity.payload("source_binding")?
    else {
        return Err(invalid("Select an original registered picture source"));
    };
    if input.asset_id.as_str() != asset_id {
        return Err(DomainError::new(
            "SOURCE_CHANGED",
            "The captured asset differs from the selected project source",
        ));
    }
    if read_interpretation(&entity)? == interpretation {
        return validate_unchanged(edit.read, &[entity]);
    }
    write_interpretation(&mut entity, interpretation.as_ref())?;
    edit.set(entity)
}
