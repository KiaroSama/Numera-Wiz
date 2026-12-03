//! Preserve the strict wire and opaque tails of stored project records.
use super::*;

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
pub(crate) const TRACK_GAIN_EXTENSION: &str = "numera_track_gain_centidb";
pub(crate) const CLIP_GAIN_EXTENSION: &str = "numera_clip_gain_centidb";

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
            && self.payload_codec_supported()
            && KNOWN_ENTITY_KINDS.contains(&self.kind.as_str())
    }
    fn payload_codec_supported(&self) -> bool {
        self.kind_version == 1
            || self.gain_track_codec()
            || self.clip_effects_codec()
            || self.clip_gain_codec()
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
        if self.kind != "clip" || !self.known() || self.clip_gain_codec() {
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
    pub fn clip_gain_codec(&self) -> bool {
        self.kind == "clip"
            && self.kind_version == 2
            && self.extensions.contains_key(CLIP_GAIN_EXTENSION)
    }

    pub fn clip_gain_centidb(&self) -> Result<i16> {
        if !self.clip_gain_codec() {
            return Ok(0);
        }
        if self.clip_effects_codec() {
            return Err(invalid(
                "An audio clip gain record cannot carry picture effects",
            ));
        }
        let raw = &self.extensions[CLIP_GAIN_EXTENSION];
        let gain = serde_json::from_str::<i16>(raw.get())
            .map_err(|_| invalid("Invalid audio clip gain field"))?;
        clip_gain::validate_clip_gain(gain)?;
        if gain == 0 {
            return Err(invalid("Unity gain uses the original clip codec"));
        }
        Ok(gain)
    }

    pub(super) fn set_clip_gain(&mut self, gain: i16) -> Result<()> {
        clip_gain::validate_clip_gain(gain)?;
        if self.kind != "clip"
            || !self.known()
            || self.clip_effects_codec()
            || (self.kind_version == 1 && self.extensions.contains_key(CLIP_GAIN_EXTENSION))
        {
            return Err(invalid("The clip record cannot be updated with audio gain"));
        }
        if gain == 0 {
            self.kind_version = 1;
            self.extensions.remove(CLIP_GAIN_EXTENSION);
        } else {
            let gain = serde_json::value::to_raw_value(&gain)
                .map_err(|error| invalid(error.to_string()))?;
            self.kind_version = 2;
            self.extensions.insert(CLIP_GAIN_EXTENSION.into(), gain);
        }
        Ok(())
    }

    pub(crate) fn gain_track_codec(&self) -> bool {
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
        self.clip_gain_centidb()?;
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
        if self.envelope_version != 1 || !self.payload_codec_supported() || self.kind != kind {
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
