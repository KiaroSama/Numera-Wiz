//! Project-wide notes are stored as an optional field of the existing root-bin payload.
use super::{ProjectId, Revision, invalid, limit};
use crate::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const GET: &str = "projects.notes.get";
pub const UPDATE: &str = "projects.notes.update";
pub const MAX_BYTES: usize = 8 * 1024;

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetInput {
    pub revision: Revision,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateInput {
    #[schemars(length(max = 8192))]
    pub body: String,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Note {
    pub project_id: ProjectId,
    pub revision: Revision,
    pub body: String,
}

#[derive(Default, Deserialize, Serialize)]
pub struct RootField {
    #[serde(default, rename = "numera_project_note_v1")]
    pub project_note: String,
}

pub fn validate(body: &str) -> Result<()> {
    if body.len() > MAX_BYTES {
        return Err(limit("Project notes exceed 8192 UTF-8 bytes"));
    }
    if body
        .chars()
        .any(|character| character.is_control() && !matches!(character, '\n' | '\r' | '\t'))
    {
        return Err(invalid(
            "Project notes contain unsupported control characters",
        ));
    }
    Ok(())
}
