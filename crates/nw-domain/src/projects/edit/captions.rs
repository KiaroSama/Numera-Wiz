//! Apply bounded caption edits through the reversible sequence patch.
use super::super::captions::{
    AddInput, CaptionTrack, Cue, MergeInput, MoveInput, RemoveInput, RetimeInput, SequenceField,
    SplitInput, UpdateInput, parse_srt,
};
use super::*;

pub(super) fn update<R: ProjectRead>(edit: &mut Edit<'_, R>, input: UpdateInput) -> Result<()> {
    edit_track(edit, &input.sequence_id, |track| {
        *track = parse_srt(&input.language, &input.document)?;
        Ok(())
    })
}

pub(super) fn split<R: ProjectRead>(edit: &mut Edit<'_, R>, input: SplitInput) -> Result<()> {
    edit_track(edit, &input.sequence_id, |track| {
        track.split(&input.cue, input.at_ms, input.text_split_policy)
    })
}

pub(super) fn retime<R: ProjectRead>(edit: &mut Edit<'_, R>, input: RetimeInput) -> Result<()> {
    edit_track(edit, &input.sequence_id, |track| {
        track.retime(&input.cue, input.start_ms, input.end_ms)
    })
}

pub(super) fn merge<R: ProjectRead>(edit: &mut Edit<'_, R>, input: MergeInput) -> Result<()> {
    edit_track(edit, &input.sequence_id, |track| track.merge(&input))
}

pub(super) fn remove<R: ProjectRead>(edit: &mut Edit<'_, R>, input: RemoveInput) -> Result<()> {
    edit_track(edit, &input.sequence_id, |track| track.remove(&input.cues))
}

pub(super) fn move_cues<R: ProjectRead>(edit: &mut Edit<'_, R>, input: MoveInput) -> Result<()> {
    edit_track(edit, &input.sequence_id, |track| {
        track.move_cues(&input.cues, input.delta_ms)
    })
}

pub(super) fn add<R: ProjectRead>(edit: &mut Edit<'_, R>, input: AddInput) -> Result<()> {
    edit_track(edit, &input.sequence_id, |track| {
        track.cues.push(Cue {
            start_ms: input.start_ms,
            end_ms: input.end_ms,
            text: input.text,
        });
        track.cues.sort_by_key(|cue| cue.start_ms);
        Ok(())
    })
}

fn edit_track<R: ProjectRead>(
    edit: &mut Edit<'_, R>,
    sequence_id: &EntityId,
    change: impl FnOnce(&mut CaptionTrack) -> Result<()>,
) -> Result<()> {
    let mut sequence = edit.get(sequence_id)?;
    sequence.semantics()?;
    if sequence.payload::<Sequence>("sequence")?.locked {
        return Err(DomainError::new(
            "ENTITY_LOCKED",
            "Caption sequence is locked",
        ));
    }
    let mut captions: SequenceField = sequence.payload("sequence")?;
    let old_document = captions.track.document()?;
    let old_language = captions.track.language.clone();
    change(&mut captions.track)?;
    if captions.track.document()? != old_document || captions.track.language != old_language {
        sequence.update(&captions)?;
        edit.set(sequence)?;
    }
    Ok(())
}
