//! Undoable project logging fields keyed by the registered asset identity.
use super::{EntityId, ProjectId, Revision, invalid, limit};
use crate::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const INSPECT: &str = "assets.metadata.inspect";
pub const UPDATE: &str = "assets.metadata.update";
pub const MAX_ITEMS: usize = 64;
pub const MAX_FIELD_BYTES: usize = 256;

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Fields {
    pub description: String,
    pub tape: String,
    pub scene: String,
    pub take: String,
    pub comment: String,
}

impl Fields {
    pub fn validate(&self) -> Result<()> {
        for value in [
            &self.description,
            &self.tape,
            &self.scene,
            &self.take,
            &self.comment,
        ] {
            if value.len() > MAX_FIELD_BYTES {
                return Err(limit("Each logging field is limited to 256 UTF-8 bytes"));
            }
            if value.chars().any(char::is_control) {
                return Err(invalid("Use single-line text for asset logging fields"));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InspectInput {
    pub asset_id: EntityId,
    pub revision: Revision,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateInput {
    pub asset_id: EntityId,
    pub fields: Fields,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub project_id: ProjectId,
    pub asset_id: EntityId,
    pub revision: Revision,
    pub fields: Fields,
}

#[derive(Default, Deserialize, Serialize)]
pub struct RootField {
    #[serde(default, rename = "numera_asset_log_v1")]
    pub items: BTreeMap<EntityId, Fields>,
}

impl RootField {
    pub fn validate(&self) -> Result<()> {
        if self.items.len() > MAX_ITEMS {
            return Err(limit("This project can retain logs for up to 64 assets"));
        }
        for fields in self.items.values() {
            fields.validate()?;
        }
        Ok(())
    }
}
