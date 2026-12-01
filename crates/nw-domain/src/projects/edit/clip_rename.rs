//! Rename one occurrence without changing its source, graph, or linked peers.
use super::*;
use serde_json::Value;

pub(super) fn rename<R: ProjectRead>(
    edit: &mut Edit<'_, R>,
    input: clip_rename::Input,
) -> Result<Value> {
    label(&input.name)?;
    let mut entity = edit.get(&input.clip_id)?;
    entity.semantics()?;
    let _: Clip = entity.payload("clip")?;
    if entity.label == input.name {
        validate_unchanged(edit.read, &[entity])?;
    } else {
        entity.label = input.name;
        edit.set(entity)?;
    }
    Ok(json!({"clip_id":input.clip_id}))
}
