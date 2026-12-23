//! Resolve one audio gain edit without expanding linked picture selections.
use super::*;
use crate::projects::clip_gain as gain;
use serde_json::Value;

pub(super) fn apply<R: ProjectRead>(edit: &mut Edit<'_, R>, input: gain::Input) -> Result<Value> {
    input.validate()?;
    let mut unchanged = Vec::new();
    for id in &input.clip_ids {
        let mut entity = edit.get(id)?;
        entity.semantics()?;
        if entity.kind != "clip" {
            return Err(invalid("Audio gain requires audio clip IDs"));
        }
        let clip: Clip = entity.payload("clip")?;
        let track = edit.clip_context(&clip)?;
        if track.kind != TrackKind::Audio {
            return Err(invalid("Audio gain applies only to audio clips"));
        }
        let previous = entity.clip_gain_centidb()?;
        let next = input.next_gain(previous)?;
        if previous == next {
            unchanged.push(entity);
        } else {
            entity.set_clip_gain(next)?;
            edit.set(entity)?;
        }
    }
    // Even an unchanged target has to satisfy its locks and semantic closure.
    if !unchanged.is_empty() {
        validate_unchanged(edit.read, &unchanged)?;
    }
    Ok(json!({}))
}
