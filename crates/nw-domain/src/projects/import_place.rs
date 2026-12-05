//! Bounded file intake followed by one exact project placement.
use super::*;
use crate::ingest::RegisterInput;

pub const COMMAND: &str = "assets.import_and_place";
pub const MAX_MEDIA_BYTES: u64 = 1024 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub media: RegisterInput,
    pub sequence_id: EntityId,
    pub track_id: EntityId,
    pub stream_index: u32,
    pub source_range: SourceSpan,
    pub sequence_start: Rational,
}

impl Input {
    pub fn validate(&self) -> Result<()> {
        match (&self.media.path, &self.media.upload_id) {
            (Some(path), None)
                if !path.is_empty()
                    && path.len() <= 4096
                    && !path.chars().any(char::is_control) => {}
            (None, Some(upload)) => validate_id(upload)?,
            _ => {
                return Err(invalid(
                    "Import exactly one bounded native path or verified upload",
                ));
            }
        }
        if let Some(deadline) = self.media.probe_timeout {
            deadline.duration()?;
        }
        if self.source_range.start < Rational::ZERO || self.sequence_start < Rational::ZERO {
            return Err(invalid("Use nonnegative asset-relative and sequence times"));
        }
        self.source_range.duration()?;
        Ok(())
    }

    pub fn placement(self, asset_id: String) -> PlaceInput {
        PlaceInput {
            sequence_id: self.sequence_id,
            track_id: self.track_id,
            source: PlaceSource::Registered {
                asset_id,
                stream_index: self.stream_index,
            },
            source_range: self.source_range,
            source_clock: Some(PlaceSourceClock::AssetRelative),
            sequence_start: self.sequence_start,
            collision: "reject".into(),
        }
    }
}
