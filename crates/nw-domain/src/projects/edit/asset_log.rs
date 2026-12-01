//! Retain the whole logging change in one reversible project patch.
use super::*;

pub(super) fn update<R: ProjectRead>(
    edit: &mut Edit<'_, R>,
    root: &EntityId,
    input: super::super::asset_log::UpdateInput,
) -> Result<()> {
    use super::super::asset_log::{Fields, RootField};
    input.fields.validate()?;
    let mut entity = edit.get(root)?;
    entity.semantics()?;
    if entity.payload::<Bin>("bin")?.locked {
        return Err(DomainError::new(
            "ENTITY_LOCKED",
            "Asset logs are in a locked root bin",
        ));
    }
    let mut stored: RootField = entity.payload("bin")?;
    let current = stored
        .items
        .get(&input.asset_id)
        .cloned()
        .unwrap_or_default();
    if current != input.fields {
        if input.fields == Fields::default() {
            stored.items.remove(&input.asset_id);
        } else {
            stored.items.insert(input.asset_id, input.fields);
        }
        stored.validate()?;
        entity.update(&stored)?;
        edit.set(entity)?;
    }
    Ok(())
}
