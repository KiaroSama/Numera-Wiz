//! Bounded presentation of the current owner's command outcomes.
use crate::{DomainError, Result, projects::Revision};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const LIST: &str = "ui.events.list";
pub const CLEAR: &str = "ui.events.clear";
pub const MAX_PAGE: usize = 128;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Completed,
    Failed,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Filter {
    #[serde(default)]
    pub outcome: Option<Outcome>,
    #[serde(default)]
    pub command_prefix: Option<String>,
}

impl Filter {
    pub fn validate(&self) -> Result<()> {
        if self.command_prefix.as_ref().is_some_and(|prefix| {
            prefix.is_empty()
                || prefix.len() > 64
                || !prefix.bytes().all(|byte| {
                    byte.is_ascii_lowercase()
                        || byte.is_ascii_digit()
                        || matches!(byte, b'.' | b'_')
                })
        }) {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "Use a lowercase command prefix",
            ));
        }
        Ok(())
    }

    pub fn matches(&self, row: &Entry) -> bool {
        self.outcome.is_none_or(|outcome| row.outcome == outcome)
            && self
                .command_prefix
                .as_ref()
                .is_none_or(|prefix| row.command.starts_with(prefix.as_str()))
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListInput {
    #[serde(default)]
    pub filter: Filter,
    #[schemars(range(min = 1, max = 128))]
    pub limit: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub sequence: Revision,
    pub command: String,
    pub outcome: Outcome,
    pub code: String,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub owner_epoch: String,
    pub through: Revision,
    pub filter: Filter,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClearInput {
    pub owner_epoch: String,
    pub through: Revision,
    pub filter: Filter,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Cleared {
    pub through: Revision,
    pub cleared: usize,
}
