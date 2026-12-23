//! Admit declared editor annotations and the selected render profile's extensions.
use super::unsupported;
use crate::{
    Result,
    projects::{
        CLIP_GAIN_EXTENSION, EntityEnvelope, SourceBinding, TRACK_GAIN_EXTENSION, Track, TrackKind,
        asset_labels, effects, source_timecode,
    },
};

pub(super) fn validate(entity: &EntityEnvelope, allow_mixed_semantics: bool) -> Result<()> {
    for key in entity.extensions.keys() {
        let admitted = match key.as_str() {
            effects::CLIP_EFFECTS_EXTENSION => allow_mixed_semantics && entity.clip_effects_codec(),
            CLIP_GAIN_EXTENSION => allow_mixed_semantics && entity.clip_gain_codec(),
            TRACK_GAIN_EXTENSION => {
                allow_mixed_semantics
                    && entity.gain_track_codec()
                    && entity.payload::<Track>("track")?.kind == TrackKind::Audio
            }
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
