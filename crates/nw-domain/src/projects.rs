//! Exact, bounded project records. Payload JSON remains opaque until a known codec is needed.
pub mod add_edit;
pub mod asset_labels;
pub mod asset_log;
pub mod asset_presets;
pub mod asset_query;
pub mod authorization;
pub mod captions;
pub mod clip_gain;
pub mod clip_participation;
pub mod clip_rename;
pub mod clipboard;
pub mod contracts;
pub mod edit;
pub mod effects;
pub mod frame_match;
pub mod gap_navigation;
pub mod import_place;
mod json;
pub mod marker_csv;
pub mod marker_navigation;
mod markers;
pub mod mix_peak;
pub use markers::*;
pub mod notes;
pub mod package_plan;
mod persisted_records;
pub(crate) use persisted_records::{CLIP_GAIN_EXTENSION, TRACK_GAIN_EXTENSION};
pub use persisted_records::{
    EntityEnvelope, EntityReference, MAX_TRACK_GAIN_CENTIDB, MIN_TRACK_GAIN_CENTIDB, ProjectHeader,
    is_unity_gain, validate_track_gain,
};
pub mod relink;
pub mod reverse_match;
pub mod source_availability;
pub mod source_clock;
pub mod source_timecode;
pub mod subsequence;
pub mod through_edits;
pub mod track_remove;
pub mod transitions;
pub mod views;
pub mod wave_projection;
use crate::{DomainError, Result, time::Rational};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const MAX_ENTITIES: usize = 16384;
pub const MAX_CHANGES: usize = 128;
pub const MAX_INDEX_WRITES: usize = 512;
pub const MAX_PATCH_BYTES: usize = 128 * 1024;
pub const MAX_PAYLOAD_BYTES: usize = 64 * 1024;
pub const MAX_CLOSURE: usize = 256;
pub fn invalid(message: impl Into<String>) -> DomainError {
    DomainError::new("VALIDATION_ERROR", message)
}
pub fn limit(message: impl Into<String>) -> DomainError {
    DomainError::new("RESOURCE_LIMIT", message)
}
pub fn hash(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
pub fn validate_id(value: &str) -> Result<()> {
    if value.len() != 36
        || !value.bytes().enumerate().all(|(i, b)| {
            if [8, 13, 18, 23].contains(&i) {
                b == b'-'
            } else {
                b.is_ascii_digit() || (b'a'..=b'f').contains(&b)
            }
        })
    {
        return Err(invalid("Expected a canonical lowercase UUID"));
    }
    Ok(())
}
macro_rules! identifier {
    ($name:ident) => {
        #[derive(
            Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
        )]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);
        impl $name {
            pub fn parse(value: impl Into<String>) -> Result<Self> {
                let value = value.into();
                validate_id(&value)?;
                Ok(Self(value))
            }
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
        impl TryFrom<String> for $name {
            type Error = DomainError;
            fn try_from(v: String) -> Result<Self> {
                Self::parse(v)
            }
        }
        impl From<$name> for String {
            fn from(v: $name) -> String {
                v.0
            }
        }
        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}
identifier!(ProjectId);
identifier!(EntityId);
identifier!(OperationId);
const KNOWN_ENTITY_KINDS: [&str; 6] = [
    "bin",
    "sequence",
    "track",
    "clip",
    "source_binding",
    "sequence_marker",
];
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(try_from = "String", into = "String")]
pub struct Revision(pub u64);
impl Revision {
    pub fn parse(value: &str) -> Result<Self> {
        let parsed = value
            .parse::<u64>()
            .map_err(|_| invalid("Invalid decimal revision"))?;
        if parsed.to_string() != value {
            return Err(invalid("Revision must be canonical unsigned decimal"));
        }
        Ok(Self(parsed))
    }
    pub fn next(self) -> Result<Self> {
        self.0
            .checked_add(1)
            .map(Self)
            .ok_or_else(|| limit("Project revision exhausted"))
    }
}
impl TryFrom<String> for Revision {
    type Error = DomainError;
    fn try_from(v: String) -> Result<Self> {
        Self::parse(&v)
    }
}
impl From<Revision> for String {
    fn from(v: Revision) -> String {
        v.0.to_string()
    }
}
impl std::fmt::Display for Revision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SourceSpan {
    pub start: Rational,
    pub end: Rational,
}
impl SourceSpan {
    pub fn duration(self) -> Result<Rational> {
        if self.end <= self.start {
            return Err(invalid("Source end must exceed start"));
        }
        self.end.checked_sub(self.start)
    }
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CompositionPolicy {
    #[serde(rename = "encoded_rgb8_straight_source_over_v1")]
    EncodedRgb8StraightSourceOverV1,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SequenceSettings {
    pub width: u32,
    pub height: u32,
    pub frame_rate: Rational,
    pub sample_rate: u32,
    pub audio_layout: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub composition: Option<CompositionPolicy>,
}
impl SequenceSettings {
    pub fn validate(&self) -> Result<()> {
        if !(1..=16384).contains(&self.width)
            || !(1..=16384).contains(&self.height)
            || self.frame_rate <= Rational::ZERO
            || self.frame_rate > Rational::new(1000, 1)?
            || !(8000..=384000).contains(&self.sample_rate)
            || !["mono", "stereo", "2.1", "3.0", "4.0", "5.1", "7.1"]
                .contains(&self.audio_layout.as_str())
        {
            return Err(invalid(
                "Invalid explicit video/sample settings or channel layout",
            ));
        }
        Ok(())
    }
}
pub fn label(value: &str) -> Result<()> {
    if value.is_empty() || value.len() > 128 || value.chars().any(char::is_control) {
        return Err(invalid(
            "Name must contain 1-128 UTF-8 bytes without controls",
        ));
    }
    Ok(())
}
pub fn grid_tick(time: Rational, grid: Rational) -> Result<u64> {
    if grid <= Rational::ZERO || time < Rational::ZERO {
        return Err(invalid(
            "Timeline times must be nonnegative on a positive explicit grid",
        ));
    }
    let ticks = time.checked_mul(grid)?;
    if ticks.denominator() != 1 {
        return Err(DomainError::new(
            "OFF_GRID",
            "Time must lie on the explicit track frame/sample grid",
        ));
    }
    ticks
        .numerator()
        .try_into()
        .map_err(|_| invalid("Grid tick exceeds u64"))
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bin {
    pub member_count: usize,
    #[serde(default)]
    pub locked: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateBinInput {
    pub parent_id: EntityId,
    pub name: String,
}
pub const BIN_UPDATE: &str = "bins.update";

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RenameBinInput {
    pub bin_id: EntityId,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sequence {
    pub settings: SequenceSettings,
    pub track_count: usize,
    #[serde(default)]
    pub locked: bool,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    Video,
    Audio,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Track {
    pub sequence_id: EntityId,
    pub kind: TrackKind,
    pub order: u32,
    pub grid: Rational,
    pub clip_count: usize,
    #[serde(default)]
    pub locked: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Clip {
    pub sequence_id: EntityId,
    pub track_id: EntityId,
    pub source_id: EntityId,
    pub occurrence_id: EntityId,
    pub source_range: SourceSpan,
    pub sequence_start: Rational,
    pub duration: Rational,
    pub rate: Rational,
    pub link_group_id: Option<EntityId>,
    #[serde(default)]
    pub locked: bool,
}
impl Clip {
    pub fn end(&self) -> Result<Rational> {
        self.sequence_start.checked_add(self.duration)
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SourceBinding {
    SolidColor {
        rgba: [f64; 4],
        duration: Rational,
    },
    Registered {
        asset_id: String,
        content_sha256: String,
        probe_sha256: String,
        stream_index: u32,
        media_kind: TrackKind,
        extent_verification: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scene_range: Option<SourceSpan>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source_clock: Option<source_clock::RegisteredClock>,
    },
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateInput {
    pub name: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TrackInput {
    pub kind: TrackKind,
    pub name: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SequenceInput {
    pub name: String,
    pub settings: SequenceSettings,
    pub tracks: Vec<TrackInput>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PlaceSource {
    SolidColor { rgba: [f64; 4], duration: Rational },
    Registered { asset_id: String, stream_index: u32 },
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlaceSourceClock {
    AssetRelative,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlaceInput {
    pub sequence_id: EntityId,
    pub track_id: EntityId,
    pub source: PlaceSource,
    pub source_range: SourceSpan,
    /// Asset-relative seconds for registered media. Omission preserves the original presentation clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_clock: Option<PlaceSourceClock>,
    pub sequence_start: Rational,
    pub collision: String,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SourcePatchCollision {
    Reject,
    Insert,
    Overwrite,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourcePatch {
    pub stream_index: u32,
    pub track_id: EntityId,
    pub source_range: SourceSpan,
    pub offset: Rational,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlacePatchedInput {
    pub sequence_id: EntityId,
    pub asset_id: String,
    pub sequence_start: Rational,
    #[schemars(length(min = 1, max = 8))]
    pub patches: Vec<SourcePatch>,
    pub collision: SourcePatchCollision,
    /// Additional captured tracks to open together in an insert.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(length(max = 16), extend("uniqueItems" = true))]
    pub sync_track_ids: Vec<EntityId>,
    /// Exact sequence markers participating in an insert. Other markers stay fixed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(length(max = 16), extend("uniqueItems" = true))]
    pub shift_marker_ids: Vec<EntityId>,
}
impl PlacePatchedInput {
    pub fn validate(&self) -> Result<()> {
        validate_id(&self.asset_id)?;
        if !(1..=8).contains(&self.patches.len())
            || self.sync_track_ids.len() > 16
            || self.shift_marker_ids.len() > 16
        {
            return Err(limit(
                "Choose 1–8 source patches and at most 16 sync tracks or markers",
            ));
        }
        if self.sequence_start < Rational::ZERO
            || (self.collision != SourcePatchCollision::Insert
                && (!self.sync_track_ids.is_empty() || !self.shift_marker_ids.is_empty()))
        {
            return Err(invalid(
                "Sync tracks and shifted markers apply only to insert at a nonnegative position",
            ));
        }
        let mut tracks = std::collections::BTreeSet::new();
        let mut streams = std::collections::BTreeSet::new();
        for patch in &self.patches {
            if patch.offset < Rational::ZERO || patch.source_range.start < Rational::ZERO {
                return Err(invalid(
                    "Source ranges and offsets use nonnegative asset-relative seconds",
                ));
            }
            patch.source_range.duration()?;
            if !tracks.insert(&patch.track_id) || !streams.insert(patch.stream_index) {
                return Err(invalid(
                    "Each source patch needs a distinct stream and destination track",
                ));
            }
        }
        if self
            .sync_track_ids
            .iter()
            .any(|track| !tracks.insert(track))
            || self
                .shift_marker_ids
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                != self.shift_marker_ids.len()
        {
            return Err(invalid(
                "Additional sync tracks and shifted markers must be distinct",
            ));
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MoveInput {
    pub clip_ids: Vec<EntityId>,
    pub delta: Rational,
    pub collision: String,
    pub link_policy: String,
    /// Relocate one explicitly selected clip within this sequence. Linked companions keep their tracks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_track_id: Option<EntityId>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LinkPolicy {
    Expand,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkInput {
    #[schemars(length(min = 1, max = 128), extend("uniqueItems" = true))]
    pub clip_ids: Vec<EntityId>,
    pub link_policy: LinkPolicy,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UnlinkInput {
    #[schemars(length(min = 1, max = 128), extend("uniqueItems" = true))]
    pub clip_ids: Vec<EntityId>,
    pub link_policy: LinkPolicy,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetClipLockedInput {
    #[schemars(length(min = 1, max = 128), extend("uniqueItems" = true))]
    pub clip_ids: Vec<EntityId>,
    pub locked: bool,
    pub link_policy: LinkPolicy,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SplitInput {
    pub clip_id: EntityId,
    pub at_sequence: Rational,
    pub link_policy: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JoinThroughEditInput {
    pub left_id: EntityId,
    pub right_id: EntityId,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RollInput {
    pub left_id: EntityId,
    pub right_id: EntityId,
    pub delta: Rational,
    pub link_policy: LinkPolicy,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SlideInput {
    pub left_id: EntityId,
    pub clip_id: EntityId,
    pub right_id: EntityId,
    pub delta: Rational,
    pub link_policy: LinkPolicy,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TrimInput {
    #[schemars(length(min = 1, max = 128), extend("uniqueItems" = true))]
    pub clip_ids: Vec<EntityId>,
    pub head: Rational,
    pub tail: Rational,
    pub link_policy: LinkPolicy,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SlipInput {
    #[schemars(length(min = 1, max = 128), extend("uniqueItems" = true))]
    pub clip_ids: Vec<EntityId>,
    pub delta: Rational,
    pub link_policy: LinkPolicy,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveGapInput {
    pub sequence_id: EntityId,
    #[schemars(length(min = 1, max = 16), extend("uniqueItems" = true))]
    pub track_ids: Vec<EntityId>,
    pub range: crate::time::TimeRange,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetTrackGainInput {
    pub track_id: EntityId,
    #[schemars(range(min = -9600, max = 2400))]
    pub gain_centidb: i16,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetTrackEnabledInput {
    pub track_id: EntityId,
    pub enabled: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetTrackLockedInput {
    pub track_id: EntityId,
    pub locked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveInput {
    pub clip_ids: Vec<EntityId>,
    pub mode: String,
    pub link_policy: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntityChange {
    pub id: EntityId,
    pub before: Option<String>,
    pub after: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProjectPatch {
    pub changes: Vec<EntityChange>,
}
impl ProjectPatch {
    pub fn inverse(&self) -> Self {
        Self {
            changes: self
                .changes
                .iter()
                .map(|c| EntityChange {
                    id: c.id.clone(),
                    before: c.after.clone(),
                    after: c.before.clone(),
                })
                .collect(),
        }
    }
    pub fn validate(&self) -> Result<()> {
        if self.changes.len() > MAX_CHANGES {
            return Err(limit("Edit exceeds 128 entity changes"));
        }
        let bytes =
            serde_json::to_vec(&(self, self.inverse())).map_err(|e| invalid(e.to_string()))?;
        if bytes.len() > MAX_PATCH_BYTES {
            return Err(limit("Forward and inverse patches exceed 128 KiB"));
        }
        let mut seen = std::collections::BTreeSet::new();
        for change in &self.changes {
            if !seen.insert(&change.id) || change.before == change.after {
                return Err(invalid("Duplicate or empty entity change"));
            }
            for raw in [&change.before, &change.after].into_iter().flatten() {
                let entity: EntityEnvelope =
                    serde_json::from_str(raw).map_err(|e| invalid(e.to_string()))?;
                entity.validate()?;
                if entity.id != change.id {
                    return Err(invalid("Patch entity ID differs"));
                }
            }
        }
        Ok(())
    }
}
#[derive(Debug, Clone)]
pub struct ResolvedEdit {
    pub base_revision: Revision,
    pub forward: ProjectPatch,
    pub inverse: ProjectPatch,
    pub changed_ids: Vec<EntityId>,
    pub created: serde_json::Value,
    pub source_requirements: Vec<SourceBinding>,
    pub compatibility_report: String,
}
