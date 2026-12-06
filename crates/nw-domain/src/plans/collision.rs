//! Exact prior output identities bound to the normal reviewed plan.
use super::{RequiredRights, invalid};
use crate::{
    Result,
    records::{FileIdentity, Plan},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct OutputCreate {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_object: Option<crate::records::NativeObjectIdentity>,
    pub path: String,
    pub collision_policy: CollisionPolicy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewed_replacement: Option<ReviewedReplacement>,
}
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CollisionPolicy {
    #[default]
    NoReplace,
    ReplaceReviewed,
}
impl CollisionPolicy {
    pub fn is_no_replace(&self) -> bool {
        *self == Self::NoReplace
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ReviewedReplacement {
    pub identity: FileIdentity,
    pub object: crate::records::NativeObjectIdentity,
    pub parent: crate::records::NativeObjectIdentity,
}
impl Plan {
    pub fn reviewed_output_replacement(&self) -> Option<&ReviewedReplacement> {
        self.required_rights
            .as_ref()
            .and_then(|rights| rights.output_create.reviewed_replacement.as_ref())
    }
}

pub(super) fn validate_replacement(plan: &Plan, rights: &RequiredRights) -> Result<()> {
    let output = &rights.output_create;
    match (output.collision_policy, &output.reviewed_replacement) {
        (CollisionPolicy::NoReplace, None) => {}
        (CollisionPolicy::ReplaceReviewed, Some(target)) => {
            if target.identity.path != output.path
                || target.identity.path == plan.source.identity.path
                || target.object.schema_version != 1
                || output.parent_object.as_ref() != Some(&target.parent)
                || target.parent.schema_version != 1
                || rights.source_read.object.as_ref() == Some(&target.object)
                || plan.external_sources().any(|source| {
                    source.source_object.as_ref() == Some(&target.object)
                        || source.identity.path == target.identity.path
                })
            {
                return Err(invalid(
                    "Reviewed replacement target conflicts with execution rights",
                ));
            }
            crate::media_execution::exact(&target.identity.bytes)?;
            crate::media_execution::hash(&target.identity.sha256)?;
        }
        _ => {
            return Err(invalid(
                "Reviewed replacement identity or policy is missing",
            ));
        }
    }
    Ok(())
}
