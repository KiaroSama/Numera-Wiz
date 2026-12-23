//! Atomic labeling of exactly the stated project items and occurrences.
use super::*;
use crate::projects::asset_labels::{self, UpdateInput};

pub(super) fn update<R: ProjectRead>(edit: &mut Edit<'_, R>, input: UpdateInput) -> Result<()> {
    input.validate()?;
    for id in input.target_ids {
        let mut entity = edit.get(&id)?;
        entity.semantics()?;
        let locked = match entity.kind.as_str() {
            "bin" => entity.payload::<Bin>("bin")?.locked,
            "sequence" => entity.payload::<Sequence>("sequence")?.locked,
            "source_binding" => {
                let _: SourceBinding = entity.payload("source_binding")?;
                let owner = entity
                    .owner_id
                    .as_ref()
                    .ok_or_else(|| invalid("Project source requires a containing bin"))?;
                edit.get(owner)?.payload::<Bin>("bin")?.locked
            }
            "clip" => {
                let clip: Clip = entity.payload("clip")?;
                edit.clip_context(&clip)?;
                false
            }
            _ => {
                return Err(invalid(
                    "Only project bins, sequences, sources and timeline clips have color labels",
                ));
            }
        };
        if locked {
            return Err(DomainError::new(
                "ENTITY_LOCKED",
                "A project label target is locked",
            ));
        }
        if asset_labels::read(&entity)?.unwrap_or_default() != input.label_id {
            asset_labels::set(&mut entity, input.label_id)?;
            edit.set(entity)?;
        } else {
            validate_unchanged(edit.read, &[entity])?;
        }
    }
    Ok(())
}
