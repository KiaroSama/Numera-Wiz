//! Admit the declared editor metadata that does not alter the media graph.
use super::unsupported;
use crate::{
    Result,
    projects::{EntityEnvelope, SourceBinding, TrackKind, asset_labels, effects, source_timecode},
};

pub(super) fn validate(entity: &EntityEnvelope, allow_picture_effects: bool) -> Result<()> {
    for key in entity.extensions.keys() {
        let admitted = match key.as_str() {
            effects::CLIP_EFFECTS_EXTENSION => allow_picture_effects && entity.clip_effects_codec(),
            asset_labels::KEY => asset_labels::read(entity)?.is_some(),
            source_timecode::INTERPRETATION_EXTENSION if entity.kind == "source_binding" => {
                matches!(
                    entity.payload::<SourceBinding>("source_binding")?,
                    SourceBinding::Registered {
                        media_kind: TrackKind::Video,
                        ..
                    }
                ) && source_timecode::read_interpretation(entity)?.is_some()
            }
            _ => false,
        };
        if !admitted {
            return Err(unsupported(
                "Compiler does not admit entity envelope extensions",
            ));
        }
    }
    Ok(())
}
