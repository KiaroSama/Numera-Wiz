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
    ACTIVE_COMMANDS, active_descriptor_refs, active_registry, descriptor, is_active_command,
    is_registered, registry, registry_fingerprint,
};
pub use json_wire::{decode_json, decode_request};

pub const MAX_COMMAND_BYTES: usize = 1024 * 1024;
pub const MAX_RESULT_BYTES: usize = 256 * 1024;
const MAX_REQUEST_ID_BYTES: usize = 128;
// Each ASCII control byte can take six JSON bytes, in addition to the enclosing quotes.
const MAX_JSON_REQUEST_ID_BYTES: usize = MAX_REQUEST_ID_BYTES * 6 + 2;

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
        if !valid_request_id(&self.request_id) {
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
fn valid_request_id(id: &str) -> bool {
    (1..=MAX_REQUEST_ID_BYTES).contains(&id.len())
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
            let receipt_id = self
                .receipt_id
                .filter(|id| crate::projects::validate_id(id).is_ok());
            let message = if receipt_id.is_some() {
                "Command was committed; its result exceeds the bounded response"
            } else {
                "Result exceeds the bounded projection; request a narrower page"
            };
            let mut response = Self::error(
                &self.request_id,
                DomainError::new("RESOURCE_LIMIT", message),
            );
            response.receipt_id = receipt_id;
            response
        }
    }

    /// Reserve wire space for any valid request ID used to replay an accepted command.
    pub fn fits_durable_result_budget(&self) -> bool {
        let Ok(id) = serde_json::to_vec(&self.request_id) else {
            return false;
        };
        serde_json::to_vec(self).is_ok_and(|encoded| {
            encoded.len() - id.len() + MAX_JSON_REQUEST_ID_BYTES <= MAX_RESULT_BYTES
        })
    }

    pub fn success(id: &str, result: impl Serialize) -> Self {
        let Ok(result) = serde_json::to_value(result) else {
            return Self::error(
                id,
                DomainError::new(
                    "SERIALIZATION_FAILED",
                    "Command result could not be serialized",
                ),
            );
        };
        Self {
            request_id: id.into(),
            ok: true,
            result: Some(result),
            error: None,
            receipt_id: None,
        }
    }
    pub fn error(id: &str, error: DomainError) -> Self {
        let id = if valid_request_id(id) {
            id
        } else {
            "invalid-request-id"
        };
        Self {
            request_id: id.into(),
            ok: false,
            result: None,
            error: Some(error),
            receipt_id: None,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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
    use crate::projects::authorization::{ProjectAction, project_action};
    match project_action(id) {
        Some(ProjectAction::Read) => ProjectContextRule::RequiredRead,
        Some(ProjectAction::Edit) => ProjectContextRule::RequiredWrite,
        None => ProjectContextRule::Forbidden,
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
    #[serde(
        default,
        skip_serializing_if = "crate::plans::CollisionPolicy::is_no_replace"
    )]
    pub overwrite: crate::plans::CollisionPolicy,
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

        let invalid_id = "x".repeat(MAX_RESULT_BYTES + 1);
        let mut invalid = Request::query("commands.list", serde_json::json!({}));
        invalid.request_id = invalid_id.clone();
        let response = Response::error(&invalid_id, invalid.validate().unwrap_err()).bounded();
        assert_eq!(response.request_id, "invalid-request-id");
        assert_eq!(response.error.as_ref().unwrap().code, "VALIDATION_ERROR");
        assert!(serde_json::to_vec(&response).unwrap().len() <= MAX_RESULT_BYTES);

        let escaped_id = "\n".repeat(128);
        let huge_result = "x".repeat(MAX_RESULT_BYTES);
        let response = Response::success(&escaped_id, &huge_result).bounded();
        assert_eq!(response.request_id, escaped_id);
        assert_eq!(response.error.as_ref().unwrap().code, "RESOURCE_LIMIT");
        assert!(serde_json::to_vec(&response).unwrap().len() <= MAX_RESULT_BYTES);

        let mut legacy = Response::success(&escaped_id, &huge_result);
        legacy.receipt_id = Some("70756b61-4eed-4e08-8000-e72e91f561cc".into());
        let bounded = legacy.clone().bounded();
        assert_eq!(bounded.request_id, legacy.request_id);
        assert_eq!(bounded.receipt_id, legacy.receipt_id);
        assert_eq!(bounded.error.as_ref().unwrap().code, "RESOURCE_LIMIT");
        assert!(serde_json::to_vec(&bounded).unwrap().len() <= MAX_RESULT_BYTES);

        struct UnsupportedResult;
        impl Serialize for UnsupportedResult {
            fn serialize<S: serde::Serializer>(
                &self,
                _: S,
            ) -> std::result::Result<S::Ok, S::Error> {
                Err(serde::ser::Error::custom("Unsupported test result"))
            }
        }
        let response = Response::success("local", UnsupportedResult);
        assert!(!response.ok && response.result.is_none() && response.receipt_id.is_none());
        assert_eq!(
            response.error.as_ref().unwrap().code,
            "SERIALIZATION_FAILED"
        );

        let response = Response::success(&invalid_id, serde_json::json!({})).bounded();
        assert_eq!(response.request_id, "invalid-request-id");
        assert_eq!(response.error.as_ref().unwrap().code, "RESOURCE_LIMIT");
        assert!(serde_json::to_vec(&response).unwrap().len() <= MAX_RESULT_BYTES);
    }
}
