//! Exact, bounded project records. Payload JSON remains opaque until a known codec is needed.
pub mod asset_log;
pub mod asset_query;
pub mod authorization;
pub mod captions;
pub mod clipboard;
pub mod contracts;
pub mod edit;
pub mod effects;
pub mod import_place;
mod json;
pub mod notes;
pub mod relink;
pub mod through_edits;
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
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SequenceSettings {
    pub width: u32,
    pub height: u32,
    pub frame_rate: Rational,
    pub sample_rate: u32,
    pub audio_layout: String,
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
// Read fields from the original JSON map; flatten's generic buffering loses RawValue.
fn read_record_field<'de, M, T>(
    map: &mut M,
    slot: &mut Option<T>,
    name: &'static str,
) -> std::result::Result<(), M::Error>
where
    M: serde::de::MapAccess<'de>,
    T: Deserialize<'de>,
{
    if slot.is_some() {
        return Err(serde::de::Error::duplicate_field(name));
    }
    *slot = Some(map.next_value()?);
    Ok(())
}
fn required_record_field<T, E: serde::de::Error>(
    slot: Option<T>,
    name: &'static str,
) -> std::result::Result<T, E> {
    slot.ok_or_else(|| E::missing_field(name))
}
#[derive(Debug, Clone, Serialize)]
pub struct ProjectHeader {
    pub envelope_version: u32,
    pub schema_major: u32,
    pub id: ProjectId,
    pub creator: String,
    pub name: String,
    pub revision: Revision,
    pub root_bin_id: EntityId,
    pub entity_count: usize,
    pub sequence_count: usize,
    pub history_root: String,
    pub materialized_revision: Revision,
    pub change_digest: String,
    pub compatibility: String,
    #[serde(flatten)]
    pub extensions: BTreeMap<String, Box<RawValue>>,
}
impl<'de> Deserialize<'de> for ProjectHeader {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        struct RecordVisitor;
        impl<'input> serde::de::Visitor<'input> for RecordVisitor {
            type Value = ProjectHeader;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a project header object")
            }
            fn visit_map<M: serde::de::MapAccess<'input>>(
                self,
                mut map: M,
            ) -> std::result::Result<Self::Value, M::Error> {
                let mut envelope_version: Option<u32> = None;
                let mut schema_major: Option<u32> = None;
                let mut id: Option<ProjectId> = None;
                let mut creator: Option<String> = None;
                let mut name: Option<String> = None;
                let mut revision: Option<Revision> = None;
                let mut root_bin_id: Option<EntityId> = None;
                let mut entity_count: Option<usize> = None;
                let mut sequence_count: Option<usize> = None;
                let mut history_root: Option<String> = None;
                let mut materialized_revision: Option<Revision> = None;
                let mut change_digest: Option<String> = None;
                let mut compatibility: Option<String> = None;
                let mut extensions = BTreeMap::new();
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "envelope_version" => {
                            read_record_field(&mut map, &mut envelope_version, "envelope_version")?
                        }
                        "schema_major" => {
                            read_record_field(&mut map, &mut schema_major, "schema_major")?
                        }
                        "id" => read_record_field(&mut map, &mut id, "id")?,
                        "creator" => read_record_field(&mut map, &mut creator, "creator")?,
                        "name" => read_record_field(&mut map, &mut name, "name")?,
                        "revision" => read_record_field(&mut map, &mut revision, "revision")?,
                        "root_bin_id" => {
                            read_record_field(&mut map, &mut root_bin_id, "root_bin_id")?
                        }
                        "entity_count" => {
                            read_record_field(&mut map, &mut entity_count, "entity_count")?
                        }
                        "sequence_count" => {
                            read_record_field(&mut map, &mut sequence_count, "sequence_count")?
                        }
                        "history_root" => {
                            read_record_field(&mut map, &mut history_root, "history_root")?
                        }
                        "materialized_revision" => read_record_field(
                            &mut map,
                            &mut materialized_revision,
                            "materialized_revision",
                        )?,
                        "change_digest" => {
                            read_record_field(&mut map, &mut change_digest, "change_digest")?
                        }
                        "compatibility" => {
                            read_record_field(&mut map, &mut compatibility, "compatibility")?
                        }
                        _ => {
                            let std::collections::btree_map::Entry::Vacant(entry) =
                                extensions.entry(key)
                            else {
                                return Err(serde::de::Error::custom(
                                    "Duplicate project extension field",
                                ));
                            };
                            entry.insert(map.next_value::<Box<RawValue>>()?);
                        }
                    }
                }
                Ok(ProjectHeader {
                    envelope_version: required_record_field::<_, M::Error>(
                        envelope_version,
                        "envelope_version",
                    )?,
                    schema_major: required_record_field::<_, M::Error>(
                        schema_major,
                        "schema_major",
                    )?,
                    id: required_record_field::<_, M::Error>(id, "id")?,
                    creator: required_record_field::<_, M::Error>(creator, "creator")?,
                    name: required_record_field::<_, M::Error>(name, "name")?,
                    revision: required_record_field::<_, M::Error>(revision, "revision")?,
                    root_bin_id: required_record_field::<_, M::Error>(root_bin_id, "root_bin_id")?,
                    entity_count: required_record_field::<_, M::Error>(
                        entity_count,
                        "entity_count",
                    )?,
                    sequence_count: required_record_field::<_, M::Error>(
                        sequence_count,
                        "sequence_count",
                    )?,
                    history_root: required_record_field::<_, M::Error>(
                        history_root,
                        "history_root",
                    )?,
                    materialized_revision: required_record_field::<_, M::Error>(
                        materialized_revision,
                        "materialized_revision",
                    )?,
                    change_digest: required_record_field::<_, M::Error>(
                        change_digest,
                        "change_digest",
                    )?,
                    compatibility: required_record_field::<_, M::Error>(
                        compatibility,
                        "compatibility",
                    )?,
                    extensions,
                })
            }
        }
        deserializer.deserialize_map(RecordVisitor)
    }
}
impl ProjectHeader {
    pub fn writable(&self) -> Result<()> {
        if self.envelope_version != 1 || self.schema_major != 1 {
            return Err(DomainError::new(
                "PROJECT_READ_ONLY",
                "Unsupported project schema/envelope; original bytes are retained",
            ));
        }
        if self.revision != self.materialized_revision {
            return Err(DomainError::new(
                "PROJECT_CORRUPT",
                "Committed project checkpoint revision differs",
            ));
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntityReference {
    pub role: String,
    pub target: EntityId,
}
#[derive(Debug, Clone, Serialize)]
pub struct EntityEnvelope {
    pub envelope_version: u32,
    pub id: EntityId,
    pub project_id: ProjectId,
    pub kind: String,
    pub kind_version: u32,
    pub owner_id: Option<EntityId>,
    pub enabled: bool,
    pub references: Vec<EntityReference>,
    pub semantic_scope: String,
    pub label: String,
    pub payload_json: String,
    pub payload_sha256: String,
    #[serde(flatten)]
    pub extensions: BTreeMap<String, Box<RawValue>>,
}
impl<'de> Deserialize<'de> for EntityEnvelope {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        struct RecordVisitor;
        impl<'input> serde::de::Visitor<'input> for RecordVisitor {
            type Value = EntityEnvelope;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a project entity envelope object")
            }
            fn visit_map<M: serde::de::MapAccess<'input>>(
                self,
                mut map: M,
            ) -> std::result::Result<Self::Value, M::Error> {
                let mut envelope_version: Option<u32> = None;
                let mut id: Option<EntityId> = None;
                let mut project_id: Option<ProjectId> = None;
                let mut kind: Option<String> = None;
                let mut kind_version: Option<u32> = None;
                let mut owner_id: Option<Option<EntityId>> = None;
                let mut enabled: Option<bool> = None;
                let mut references: Option<Vec<EntityReference>> = None;
                let mut semantic_scope: Option<String> = None;
                let mut label: Option<String> = None;
                let mut payload_json: Option<String> = None;
                let mut payload_sha256: Option<String> = None;
                let mut extensions = BTreeMap::new();
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "envelope_version" => {
                            read_record_field(&mut map, &mut envelope_version, "envelope_version")?
                        }
                        "id" => read_record_field(&mut map, &mut id, "id")?,
                        "project_id" => read_record_field(&mut map, &mut project_id, "project_id")?,
                        "kind" => read_record_field(&mut map, &mut kind, "kind")?,
                        "kind_version" => {
                            read_record_field(&mut map, &mut kind_version, "kind_version")?
                        }
                        "owner_id" => read_record_field(&mut map, &mut owner_id, "owner_id")?,
                        "enabled" => read_record_field(&mut map, &mut enabled, "enabled")?,
                        "references" => read_record_field(&mut map, &mut references, "references")?,
                        "semantic_scope" => {
                            read_record_field(&mut map, &mut semantic_scope, "semantic_scope")?
                        }
                        "label" => read_record_field(&mut map, &mut label, "label")?,
                        "payload_json" => {
                            read_record_field(&mut map, &mut payload_json, "payload_json")?
                        }
                        "payload_sha256" => {
                            read_record_field(&mut map, &mut payload_sha256, "payload_sha256")?
                        }
                        _ => {
                            let std::collections::btree_map::Entry::Vacant(entry) =
                                extensions.entry(key)
                            else {
                                return Err(serde::de::Error::custom(
                                    "Duplicate project extension field",
                                ));
                            };
                            entry.insert(map.next_value::<Box<RawValue>>()?);
                        }
                    }
                }
                Ok(EntityEnvelope {
                    envelope_version: required_record_field::<_, M::Error>(
                        envelope_version,
                        "envelope_version",
                    )?,
                    id: required_record_field::<_, M::Error>(id, "id")?,
                    project_id: required_record_field::<_, M::Error>(project_id, "project_id")?,
                    kind: required_record_field::<_, M::Error>(kind, "kind")?,
                    kind_version: required_record_field::<_, M::Error>(
                        kind_version,
                        "kind_version",
                    )?,
                    owner_id: owner_id.flatten(),
                    enabled: required_record_field::<_, M::Error>(enabled, "enabled")?,
                    references: required_record_field::<_, M::Error>(references, "references")?,
                    semantic_scope: required_record_field::<_, M::Error>(
                        semantic_scope,
                        "semantic_scope",
                    )?,
                    label: required_record_field::<_, M::Error>(label, "label")?,
                    payload_json: required_record_field::<_, M::Error>(
                        payload_json,
                        "payload_json",
                    )?,
                    payload_sha256: required_record_field::<_, M::Error>(
                        payload_sha256,
                        "payload_sha256",
                    )?,
                    extensions,
                })
            }
        }
        deserializer.deserialize_map(RecordVisitor)
    }
}
const TRACK_GAIN_EXTENSION: &str = "numera_track_gain_centidb";

pub const MIN_TRACK_GAIN_CENTIDB: i16 = -9600;
pub const MAX_TRACK_GAIN_CENTIDB: i16 = 2400;

pub fn is_unity_gain(gain: &i16) -> bool {
    *gain == 0
}

pub fn validate_track_gain(gain: i16) -> Result<()> {
    if !(MIN_TRACK_GAIN_CENTIDB..=MAX_TRACK_GAIN_CENTIDB).contains(&gain) {
        return Err(invalid("Track gain must be between -96.00 and +24.00 dB"));
    }
    Ok(())
}

impl EntityEnvelope {
    pub fn new(
        project: &ProjectId,
        id: EntityId,
        kind: &str,
        owner: Option<EntityId>,
        name: String,
        payload: &impl Serialize,
    ) -> Result<Self> {
        label(&name)?;
        let payload_json = serde_json::to_string(payload).map_err(|e| invalid(e.to_string()))?;
        let mut value = Self {
            envelope_version: 1,
            id,
            project_id: project.clone(),
            kind: kind.into(),
            kind_version: 1,
            owner_id: owner.clone(),
            enabled: true,
            references: Vec::new(),
            semantic_scope: "entity".into(),
            label: name,
            payload_sha256: hash(payload_json.as_bytes()),
            payload_json,
            extensions: BTreeMap::new(),
        };
        if let Some(target) = owner {
            value.references.push(EntityReference {
                role: "ownership".into(),
                target,
            });
        }
        value.validate()?;
        Ok(value)
    }
    pub fn validate(&self) -> Result<()> {
        label(&self.label)?;
        if self.payload_json.len() > MAX_PAYLOAD_BYTES
            || self.references.len() > 128
            || self.extensions.len() > 64
        {
            return Err(limit("Entity payload or reference budget exceeded"));
        }
        json::validate(&self.payload_json)?;
        if hash(self.payload_json.as_bytes()) != self.payload_sha256 {
            return Err(DomainError::new(
                "PROJECT_CORRUPT",
                "Entity payload hash mismatch",
            ));
        }
        Ok(())
    }
    pub fn known(&self) -> bool {
        self.envelope_version == 1
            && (self.kind_version == 1 || self.gain_track_codec() || self.clip_effects_codec())
            && KNOWN_ENTITY_KINDS.contains(&self.kind.as_str())
    }
    pub fn clip_effects_codec(&self) -> bool {
        self.kind == "clip"
            && self.kind_version == 2
            && self
                .extensions
                .contains_key(effects::CLIP_EFFECTS_EXTENSION)
    }
    pub fn clip_effects(&self) -> Result<Vec<effects::ClipEffect>> {
        let Some(raw) = self.extensions.get(effects::CLIP_EFFECTS_EXTENSION) else {
            return Ok(Vec::new());
        };
        if !self.clip_effects_codec() {
            return Err(invalid(
                "Clip effect stack requires the version 2 clip codec",
            ));
        }
        let stack: Vec<effects::ClipEffect> =
            serde_json::from_str(raw.get()).map_err(|error| invalid(error.to_string()))?;
        if stack.is_empty() {
            return Err(invalid(
                "An empty effect stack uses the original clip codec",
            ));
        }
        effects::validate_stack(&stack)?;
        Ok(stack)
    }
    pub fn set_clip_effects(&mut self, stack: &[effects::ClipEffect]) -> Result<()> {
        if self.kind != "clip" || !self.known() {
            return Err(invalid(
                "A supported clip entity is required for an effect stack",
            ));
        }
        effects::validate_stack(stack)?;
        if stack.is_empty() {
            self.kind_version = 1;
            self.extensions.remove(effects::CLIP_EFFECTS_EXTENSION);
        } else {
            self.kind_version = 2;
            self.extensions.insert(
                effects::CLIP_EFFECTS_EXTENSION.into(),
                serde_json::value::to_raw_value(stack)
                    .map_err(|error| invalid(error.to_string()))?,
            );
        }
        Ok(())
    }
    fn gain_track_codec(&self) -> bool {
        self.kind == "track"
            && self.kind_version == 2
            && self.extensions.contains_key(TRACK_GAIN_EXTENSION)
    }
    pub fn track_gain_centidb(&self) -> Result<i16> {
        if !self.gain_track_codec() {
            return Ok(0);
        }
        let raw = &self.extensions[TRACK_GAIN_EXTENSION];
        let gain = serde_json::from_str::<i16>(raw.get())
            .map_err(|_| invalid("Invalid track gain field"))?;
        validate_track_gain(gain)?;
        if gain == 0 {
            return Err(invalid("Unity gain uses the original track codec"));
        }
        Ok(gain)
    }
    pub fn set_track_gain(&mut self, gain: i16) -> Result<()> {
        validate_track_gain(gain)?;
        if gain == 0 {
            self.kind_version = 1;
            self.extensions.remove(TRACK_GAIN_EXTENSION);
        } else {
            self.kind_version = 2;
            self.extensions.insert(
                TRACK_GAIN_EXTENSION.into(),
                serde_json::value::to_raw_value(&gain)
                    .map_err(|error| invalid(error.to_string()))?,
            );
        }
        Ok(())
    }
    pub fn envelope_semantics_supported(&self) -> bool {
        self.envelope_version == 1
            && ["project", "sequence", "track", "entity", "annotation"]
                .contains(&self.semantic_scope.as_str())
            && self.references.iter().all(|r| {
                ["ownership", "semantic_input", "source", "link"].contains(&r.role.as_str())
            })
    }
    pub fn semantics(&self) -> Result<()> {
        if !self.envelope_semantics_supported() {
            return Err(DomainError::new(
                "PROJECT_READ_ONLY",
                "Unsupported envelope reference/scope semantics",
            ));
        }
        if self.gain_track_codec() {
            self.track_gain_centidb()?;
        }
        if self.kind == "clip"
            && self
                .extensions
                .contains_key(effects::CLIP_EFFECTS_EXTENSION)
        {
            self.clip_effects()?;
        }
        if self.enabled && !self.known() && self.semantic_scope != "annotation" {
            return Err(DomainError::new(
                "UNSUPPORTED_SEMANTIC_NODE",
                "Enabled unknown semantic node affects this edit",
            ));
        }
        Ok(())
    }
    pub fn payload<T: DeserializeOwned>(&self, kind: &str) -> Result<T> {
        self.validate()?;
        if self.envelope_version != 1
            || (self.kind_version != 1 && !self.gain_track_codec() && !self.clip_effects_codec())
            || self.kind != kind
        {
            return Err(DomainError::new(
                "UNSUPPORTED_SEMANTIC_NODE",
                "A supported entity codec is required",
            ));
        }
        serde_json::from_str(&self.payload_json).map_err(|e| invalid(e.to_string()))
    }
    /// Overlay only known top-level fields; opaque extension values retain their original number/text bytes.
    pub fn update(&mut self, payload: &impl Serialize) -> Result<()> {
        self.validate()?;
        let mut original: BTreeMap<String, Box<RawValue>> =
            serde_json::from_str(&self.payload_json).map_err(|e| invalid(e.to_string()))?;
        let encoded = serde_json::to_string(payload).map_err(|e| invalid(e.to_string()))?;
        let fields: BTreeMap<String, Box<RawValue>> =
            serde_json::from_str(&encoded).map_err(|e| invalid(e.to_string()))?;
        original.extend(fields);
        let mut candidate = self.clone();
        candidate.payload_json =
            serde_json::to_string(&original).map_err(|e| invalid(e.to_string()))?;
        candidate.payload_sha256 = hash(candidate.payload_json.as_bytes());
        candidate.validate()?;
        *self = candidate;
        Ok(())
    }
    pub fn bytes(&self) -> Result<String> {
        let raw = serde_json::to_string(self).map_err(|e| invalid(e.to_string()))?;
        if raw.len() > 192 * 1024 {
            return Err(limit("Entity envelope exceeds its bounded detail section"));
        }
        Ok(raw)
    }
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MarkerColor {
    Blue,
    Green,
    Orange,
    Red,
    Violet,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SequenceMarkerInput {
    pub sequence_id: EntityId,
    pub name: String,
    pub at: Rational,
    pub length: Rational,
    pub color: MarkerColor,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SequenceMarkerTarget {
    pub sequence_id: EntityId,
    pub marker_id: EntityId,
}
pub const MARKER_UPDATE: &str = "markers.update";
pub const MAX_MARKER_COMMENT_BYTES: usize = 1024;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateMarkerInput {
    pub sequence_id: EntityId,
    pub marker_id: EntityId,
    pub name: String,
    pub at: Rational,
    pub length: Rational,
    pub color: MarkerColor,
    #[serde(default)]
    #[schemars(length(max = 1024))]
    pub comment: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SequenceMarker {
    pub at: Rational,
    pub length: Rational,
    pub color: MarkerColor,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}
impl SequenceMarker {
    pub fn position_on(&self, frame_rate: Rational) -> Result<u64> {
        if self.comment.as_ref().is_some_and(|comment| {
            comment.len() > MAX_MARKER_COMMENT_BYTES
                || comment
                    .chars()
                    .any(|character| character.is_control() && !matches!(character, '\n' | '\t'))
        }) {
            return Err(invalid(
                "Marker comment must fit 1024 UTF-8 bytes with only newline and tab controls",
            ));
        }
        if self.length < Rational::ZERO {
            return Err(invalid("Marker length must be nonnegative"));
        }
        let position = grid_tick(self.at, frame_rate)?;
        grid_tick(self.at.checked_add(self.length)?, frame_rate)?;
        Ok(position)
    }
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
