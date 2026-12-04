//! Canonical envelopes and headless discovery; no UI registration is required.
use crate::{
    DomainError, Result,
    mux::{CleanIntent, Stream},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

mod catalog;
mod json_wire;
mod results;

pub use catalog::{
    ACTIVE_COMMANDS, active_registry, descriptor, is_registered, registry, registry_fingerprint,
};
pub use json_wire::{decode_json, decode_request};

pub const MAX_COMMAND_BYTES: usize = 1024 * 1024;
pub const MAX_RESULT_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CommandRef {
    pub id: String,
    pub version: u32,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectRef {
    pub id: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "project_revision_field"
    )]
    pub expected_revision: Option<String>,
}
fn project_revision_field<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<String>, D::Error> {
    String::deserialize(deserializer).map(Some)
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub api_version: u32,
    pub request_id: String,
    pub command: CommandRef,
    #[serde(default)]
    pub project: Option<ProjectRef>,
    #[serde(default)]
    pub replay_scope: Option<String>,
    #[serde(default)]
    pub idempotency_key: Option<String>,
    pub params: Value,
}
impl Request {
    pub fn query(id: &str, params: Value) -> Self {
        Self {
            api_version: 1,
            request_id: "local".into(),
            command: CommandRef {
                id: id.into(),
                version: 1,
            },
            project: None,
            replay_scope: None,
            idempotency_key: None,
            params,
        }
    }
    pub fn validate(&self) -> Result<()> {
        if self.api_version != 1 || self.command.version != 1 {
            return Err(DomainError::new(
                "UNSUPPORTED_VERSION",
                "Only application and command version 1 is admitted",
            ));
        }
        if self.request_id.is_empty() || self.request_id.len() > 128 {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "request_id must contain 1-128 bytes",
            ));
        }
        let descriptor = descriptor(&self.command.id)
            .ok_or_else(|| DomainError::new("UNKNOWN_COMMAND", "Command is not registered"))?;
        match (descriptor.project_context, &self.project) {
            (ProjectContextRule::Forbidden, None) => {}
            (ProjectContextRule::RequiredRead, Some(project))
                if project.expected_revision.is_none() =>
            {
                crate::projects::validate_id(&project.id)?;
            }
            (ProjectContextRule::RequiredWrite, Some(project)) => {
                crate::projects::validate_id(&project.id)?;
                crate::projects::Revision::parse(
                    project.expected_revision.as_deref().ok_or_else(|| {
                        DomainError::new(
                            "VALIDATION_ERROR",
                            "Project writes require expected_revision",
                        )
                    })?,
                )?;
            }
            _ => {
                return Err(DomainError::new(
                    "VALIDATION_ERROR",
                    "Project context does not match this command's read/write contract",
                ));
            }
        }
        if !self.params.is_object() {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "params must be an object",
            ));
        }
        Ok(())
    }
    pub fn structural_digest(&self) -> String {
        use sha2::{Digest, Sha256};
        let canonical = serde_json::json!({"api_version":self.api_version,"command":self.command,"project":self.project,"params":self.params});
        hex::encode(Sha256::digest(
            serde_json::to_vec(&canonical_order(canonical)).expect("JSON value serializes"),
        ))
    }
}
fn canonical_order(value: Value) -> Value {
    match value {
        Value::Object(object) => {
            let mut pairs = object.into_iter().collect::<Vec<_>>();
            pairs.sort_by(|left, right| left.0.cmp(&right.0));
            Value::Object(
                pairs
                    .into_iter()
                    .map(|(key, value)| (key, canonical_order(value)))
                    .collect(),
            )
        }
        Value::Array(values) => Value::Array(values.into_iter().map(canonical_order).collect()),
        scalar => scalar,
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Response {
    pub request_id: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<DomainError>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub receipt_id: Option<String>,
}
impl Response {
    pub fn bounded(self) -> Self {
        if serde_json::to_vec(&self).is_ok_and(|bytes| bytes.len() <= MAX_RESULT_BYTES) {
            self
        } else {
            Self::error(
                &self.request_id,
                DomainError::new(
                    "RESOURCE_LIMIT",
                    "Result exceeds the bounded projection; request a narrower page",
                ),
            )
        }
    }

    pub fn success(id: &str, result: impl Serialize) -> Self {
        Self {
            request_id: id.into(),
            ok: true,
            result: Some(serde_json::to_value(result).expect("serializable result")),
            error: None,
            receipt_id: None,
        }
    }
    pub fn error(id: &str, error: DomainError) -> Self {
        Self {
            request_id: id.into(),
            ok: false,
            result: None,
            error: Some(error),
            receipt_id: None,
        }
    }
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StateClass {
    Query,
    Bootstrap,
    DurableMutation,
    VolatileSession,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProjectContextRule {
    #[default]
    Forbidden,
    RequiredRead,
    RequiredWrite,
}
impl ProjectContextRule {
    fn forbidden(&self) -> bool {
        *self == Self::Forbidden
    }
}
fn project_context(id: &str) -> ProjectContextRule {
    match id {
        "projects.inspect"
        | crate::projects::package_plan::COMMAND
        | crate::projects::asset_query::COMMAND
        | crate::viewport::OPEN
        | crate::projects::notes::GET
        | crate::projects::asset_log::INSPECT
        | crate::projects::relink::REVIEW
        | crate::projects::captions::EXPORT
        | crate::projects::captions::EXPORT_VTT
        | "sequences.inspect"
        | crate::projects::clipboard::COPY
        | "markers.wave_projection"
        | crate::projects::marker_csv::COMMAND
        | crate::projects::marker_navigation::COMMAND
        | crate::projects::gap_navigation::COMMAND
        | crate::projects::through_edits::COMMAND
        | crate::projects::reverse_match::COMMAND
        | crate::projects::frame_match::COMMAND
        | crate::projects::source_timecode::COMMAND
        | crate::projects::source_availability::COMMAND
        | "timeline.render"
        | "timeline.preview_frame"
        | crate::preview::FRAME_EXPORT_COMMAND
        | crate::gif_export::COMMAND
        | crate::scopes::COMMAND
        | crate::scopes::STATISTICS_COMMAND
        | crate::preview::PROGRAM_SEGMENT_COMMAND
        | crate::preview::PROGRAM_PLAYBACK_COMMAND
        | "timeline.render_mixed"
        | crate::projects::mix_peak::COMMAND
        | "interchange.edl.export"
        | "interchange.otio.export"
        | "interchange.fcp7.export"
        | "interchange.fcpxml.export"
        | "interchange.aaf.export"
        | "interchange.omf.export" => ProjectContextRule::RequiredRead,
        "bins.add"
        | crate::projects::BIN_UPDATE
        | crate::projects::notes::UPDATE
        | crate::projects::asset_log::UPDATE
        | crate::projects::asset_labels::UPDATE
        | crate::projects::source_timecode::UPDATE
        | crate::projects::relink::APPLY
        | crate::projects::captions::UPDATE
        | crate::projects::captions::SPLIT
        | crate::projects::captions::RETIME
        | crate::projects::captions::MERGE
        | crate::projects::captions::REMOVE
        | crate::projects::captions::ADD
        | crate::projects::captions::MOVE
        | "sequences.create"
        | crate::projects::subsequence::COMMAND
        | "clips.place"
        | "clips.place_patched"
        | crate::projects::import_place::COMMAND
        | "clips.move"
        | crate::projects::clip_rename::COMMAND
        | crate::projects::clipboard::DUPLICATE
        | "clips.link"
        | "clips.unlink"
        | "clips.split"
        | crate::projects::add_edit::COMMAND
        | "clips.join_through_edit"
        | crate::projects::through_edits::JOIN
        | "clips.trim"
        | "clips.slip"
        | "clips.roll"
        | "clips.slide"
        | "clips.set_locked"
        | crate::projects::clip_participation::COMMAND
        | "clips.remove"
        | "tracks.set_enabled"
        | "tracks.set_locked"
        | crate::projects::track_remove::COMMAND
        | "markers.place"
        | crate::projects::MARKER_UPDATE
        | "markers.remove"
        | crate::scene_analysis::APPLY_COMMAND
        | crate::scene_analysis::PLACE_COMMAND
        | "timeline.remove_gap"
        | "mixer.set_track_gain"
        | crate::projects::clip_gain::COMMAND
        | crate::projects::clipboard::APPLY_PICTURE_ATTRIBUTES
        | "effects.add"
        | "effects.update"
        | "effects.remove"
        | crate::projects::transitions::ADD
        | crate::projects::transitions::REMOVE
        | "interchange.edl.import"
        | "interchange.otio.import"
        | "interchange.fcp7.import"
        | "interchange.fcpxml.import"
        | "interchange.aaf.import"
        | "interchange.omf.import"
        | "history.undo"
        | "history.redo" => ProjectContextRule::RequiredWrite,
        _ => ProjectContextRule::Forbidden,
    }
}
fn descriptor_schema_version_default() -> u32 {
    1
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Descriptor {
    #[serde(default = "descriptor_schema_version_default")]
    pub descriptor_schema_version: u32,
    pub id: String,
    pub version: u32,
    pub label: String,
    pub state_class: StateClass,
    pub qualification: String,
    pub params_schema: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_schema: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authorization_requirements:
        Option<crate::projects::authorization::AuthorizationRequirements>,
    #[serde(default, skip_serializing_if = "ProjectContextRule::forbidden")]
    pub project_context: ProjectContextRule,
}

#[derive(Serialize)]
pub struct CommandCatalogEntry<'a> {
    descriptor_schema_version: u32,
    id: &'a str,
    version: u32,
    label: &'a str,
    state_class: StateClass,
    qualification: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    authorization_requirements:
        Option<&'a crate::projects::authorization::AuthorizationRequirements>,
    #[serde(skip_serializing_if = "ProjectContextRule::forbidden")]
    project_context: ProjectContextRule,
}

impl Descriptor {
    pub fn catalog_entry(&self) -> CommandCatalogEntry<'_> {
        CommandCatalogEntry {
            descriptor_schema_version: self.descriptor_schema_version,
            id: &self.id,
            version: self.version,
            label: &self.label,
            state_class: self.state_class,
            qualification: &self.qualification,
            authorization_requirements: self.authorization_requirements.as_ref(),
            project_context: self.project_context,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Empty {}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PathInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe_timeout: Option<crate::execution::DeadlinePolicy>,
    pub path: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IdInput {
    pub id: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResolveInput {
    pub streams: Vec<Stream>,
    pub intent: CleanIntent,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CleanInput {
    #[serde(default)]
    pub execution_limits: crate::execution::CleanupLimits,
    #[serde(default)]
    pub file_times: crate::file_times::FileTimeRequest,
    pub asset_id: String,
    pub output: String,
    pub intent: CleanIntent,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExtractInput {
    pub asset_id: String,
    pub stream_index: u32,
    pub output: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SubmitInput {
    pub plan_id: String,
    pub plan_hash: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MediaSubmitInput {
    #[schemars(length(min = 1, max = 131072))]
    pub media_plan_json: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum SubmissionInput {
    Legacy(SubmitInput),
    MediaV1(MediaSubmitInput),
}
pub fn parse<T: serde::de::DeserializeOwned>(value: Value) -> Result<T> {
    serde_json::from_value(value).map_err(|e| DomainError::new("VALIDATION_ERROR", e.to_string()))
}
#[cfg(test)]
mod test_cases;
#[cfg(test)]
mod tests {
    #[test]
    fn digest_excludes_correlation_but_not_semantics() {
        super::test_cases::digest_excludes_correlation_but_not_semantics();
    }
    #[test]
    fn duplicate_context_is_rejected() {
        super::test_cases::duplicate_context_is_rejected();
    }
}

#[cfg(test)]
mod strict_json_tests {
    #[test]
    fn structural_depth_budget_ignores_brackets_in_strings() {
        let too_deep = format!("{}0{}", "[".repeat(65), "]".repeat(65));
        assert_eq!(
            super::decode_json(too_deep.as_bytes()).unwrap_err().code,
            "RESOURCE_LIMIT"
        );
        let quoted = serde_json::to_vec(&serde_json::json!({"literal":"[".repeat(100)})).unwrap();
        assert!(super::decode_json(&quoted).is_ok());
    }
    #[test]
    fn duplicate_nested_parameters_are_not_last_writer_wins() {
        assert!(super::decode_json(br#"{"params":{"index":0,"index":1}}"#).is_err());
        assert!(super::decode_json(br#"{"params":{"index":0}}"#).is_ok());
    }
}

#[cfg(test)]
mod request_budget_tests {
    use super::*;
    #[test]
    fn strict_request_decoder_admits_the_documented_one_mib_boundary() {
        let input = format!(r#"{{"value":"{}"}}"#, "x".repeat(MAX_COMMAND_BYTES - 12));
        assert_eq!(input.len(), MAX_COMMAND_BYTES);
        assert_eq!(
            decode_json(input.as_bytes()).unwrap()["value"]
                .as_str()
                .unwrap()
                .len(),
            MAX_COMMAND_BYTES - 12
        );
        let mut oversized = input.into_bytes();
        oversized.push(b' ');
        assert_eq!(decode_json(&oversized).unwrap_err().code, "RESOURCE_LIMIT");
    }
}
