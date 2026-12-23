//! Read-only inventory of direct registered sources for one selected sequence.
use super::{EntityId, ProjectId, Revision};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const COMMAND: &str = "projects.package_plan";
pub const MAX_DIRECT_ASSETS: usize = 32;
pub const MAX_CONTENT_REVIEW_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub sequence_id: EntityId,
    pub revision: Revision,
    #[serde(default)]
    pub verify_content: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    DirectRegisteredWholeFiles,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RegisteredSource {
    pub asset_id: String,
    pub registered_bytes: String,
    pub registered_sha256: String,
    #[schemars(length(min = 1, max = 128))]
    pub referenced_streams: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Preview {
    pub project_id: ProjectId,
    pub sequence_id: EntityId,
    pub revision: Revision,
    pub scope: Scope,
    #[schemars(length(max = 32))]
    pub sources: Vec<RegisteredSource>,
    pub generated_clip_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_review: Option<ContentReview>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IssueReason {
    Unavailable,
    SourceChanged,
    UnsupportedDependency,
    ByteBudget,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DependencyIssue {
    pub clip_id: EntityId,
    pub source_binding_id: EntityId,
    pub reason: IssueReason,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContentReview {
    pub checked_bytes: String,
    #[schemars(length(max = 128))]
    pub issues: Vec<DependencyIssue>,
}
