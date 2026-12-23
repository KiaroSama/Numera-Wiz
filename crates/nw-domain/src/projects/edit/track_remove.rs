use super::*;

pub(super) fn apply<R: ProjectRead>(
    edit: &mut Edit<'_, R>,
    input: super::super::track_remove::Input,
) -> Result<()> {
    let [track_id] = input.track_ids;
    let mut sequence_entity = edit.get(&input.sequence_id)?;
    sequence_entity.semantics()?;
    let mut sequence: Sequence = sequence_entity.payload("sequence")?;
    let track_entity = edit.get(&track_id)?;
    track_entity.semantics()?;
    let track: Track = track_entity.payload("track")?;
    if track.sequence_id != input.sequence_id
        || track_entity.owner_id.as_ref() != Some(&sequence_entity.id)
    {
        return Err(invalid(
            "The track does not belong to the selected sequence",
        ));
    }
    if sequence.locked || track.locked {
        return Err(DomainError::new(
            "ENTITY_LOCKED",
            "The track or sequence is locked",
        ));
    }
    if sequence.track_count <= 1 {
        return Err(DomainError::new(
            "LAST_SEQUENCE_TRACK",
            "The sequence must keep at least one track",
        ));
    }
    if track.clip_count != 0 {
        return Err(DomainError::new(
            "TRACK_NOT_EMPTY",
            "The track contains clips",
        ));
    }
    sequence.track_count -= 1;
    sequence_entity.update(&json!({"track_count":sequence.track_count}))?;
    edit.set(sequence_entity)?;
    edit.delete(&track_id)
}
