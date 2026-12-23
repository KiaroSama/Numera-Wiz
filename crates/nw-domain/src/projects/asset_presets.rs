//! Named, principal-owned asset query settings. Project and bin are chosen when applied.
use super::{EntityId, Revision, asset_query, label, limit};
use crate::{DomainError, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const LIST: &str = "ui.asset_view_presets.list";
pub const SAVE: &str = "ui.asset_view_presets.save";
pub const RENAME: &str = "ui.asset_view_presets.rename";
pub const REMOVE: &str = "ui.asset_view_presets.remove";
pub const MAX_PRESETS: usize = 16;
// Bound replay work and worst-case encoded storage independently of active slots.
const MAX_SAVED_CHANGES: usize = 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Options {
    #[serde(default)]
    pub filter: Option<asset_query::Filter>,
    #[serde(default)]
    pub sort: asset_query::Sort,
}

impl Options {
    pub fn validate(&self) -> Result<()> {
        if let Some(filter) = &self.filter {
            filter.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Save {
    pub expected_revision: Revision,
    #[schemars(length(min = 1, max = 128))]
    pub name: String,
    pub options: Options,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rename {
    pub expected_revision: Revision,
    pub preset_id: EntityId,
    #[schemars(length(min = 1, max = 128))]
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Remove {
    pub expected_revision: Revision,
    pub preset_id: EntityId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    #[schemars(extend("pattern" = "^[a-f0-9]{8}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{12}$"))]
    pub id: EntityId,
    #[schemars(length(min = 1, max = 128))]
    pub name: String,
    pub options: Options,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    #[schemars(extend("pattern" = "^(0|[1-9][0-9]*)$"))]
    pub revision: Revision,
    #[schemars(length(max = 16))]
    pub presets: Vec<Preset>,
}

impl Default for Catalog {
    fn default() -> Self {
        Self {
            revision: Revision(0),
            presets: Vec::new(),
        }
    }
}

impl Catalog {
    pub fn validate(&self) -> Result<()> {
        if self.presets.len() > MAX_PRESETS {
            return Err(limit("Asset view preset limit is sixteen"));
        }
        if self.revision.0 < self.presets.len() as u64 {
            return Err(DomainError::new(
                "PROJECT_CORRUPT",
                "Asset view preset revision differs from the saved rows",
            ));
        }
        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        for preset in &self.presets {
            label(&preset.name)?;
            preset.options.validate()?;
            if !ids.insert(&preset.id) || !names.insert(preset.name.to_lowercase()) {
                return Err(DomainError::new(
                    "OBJECT_CONFLICT",
                    "Asset view preset names must be distinct",
                ));
            }
        }
        Ok(())
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Change {
    Save { preset: Preset },
    Rename { preset_id: EntityId, name: String },
    Remove { preset_id: EntityId },
}

impl Change {
    fn apply(&self, catalog: &mut Catalog, used_ids: &mut BTreeSet<EntityId>) -> Result<bool> {
        match self {
            Self::Save { preset } => {
                if !used_ids.insert(preset.id.clone()) {
                    return Err(DomainError::new(
                        "OBJECT_CONFLICT",
                        "Asset view preset identity has already been used",
                    ));
                }
                catalog.presets.push(preset.clone());
            }
            Self::Rename { preset_id, name } => {
                let preset = catalog
                    .presets
                    .iter_mut()
                    .find(|row| row.id == *preset_id)
                    .ok_or_else(DomainError::object_not_found)?;
                if preset.name == *name {
                    return Ok(false);
                }
                preset.name = name.clone();
            }
            Self::Remove { preset_id } => {
                let index = catalog
                    .presets
                    .iter()
                    .position(|row| row.id == *preset_id)
                    .ok_or_else(DomainError::object_not_found)?;
                catalog.presets.remove(index);
            }
        }
        catalog.revision = catalog.revision.next()?;
        catalog.validate()?;
        Ok(true)
    }
}

/// The original save-only rows remain readable as the base of this append-only journal.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    revision: Revision,
    presets: Vec<Preset>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    changes: Vec<Change>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            revision: Revision(0),
            presets: Vec::new(),
            changes: Vec::new(),
        }
    }
}

impl State {
    fn replay(&self) -> Result<(Catalog, BTreeSet<EntityId>)> {
        if self.changes.len() > MAX_SAVED_CHANGES
            || self.presets.len() > MAX_PRESETS
            || self.revision.0 != (self.presets.len() + self.changes.len()) as u64
        {
            return Err(DomainError::new(
                "STORAGE_ERROR",
                "Asset view preset journal has invalid bounds or revision",
            ));
        }
        let mut catalog = Catalog {
            revision: Revision(self.presets.len() as u64),
            presets: self.presets.clone(),
        };
        catalog.validate()?;
        let mut used_ids = self
            .presets
            .iter()
            .map(|preset| preset.id.clone())
            .collect();
        for change in &self.changes {
            if !change.apply(&mut catalog, &mut used_ids)? {
                return Err(DomainError::new(
                    "STORAGE_ERROR",
                    "Asset view preset journal contains a redundant change",
                ));
            }
        }
        Ok((catalog, used_ids))
    }

    pub fn catalog(&self) -> Result<Catalog> {
        self.replay().map(|(catalog, _)| catalog)
    }

    pub fn change(mut self, expected: Revision, change: Change) -> Result<(Self, Catalog)> {
        if expected != self.revision {
            return Err(DomainError::new(
                "STALE_REVISION",
                "Asset view presets changed; reload them before editing",
            ));
        }
        let (mut catalog, mut ids) = self.replay()?;
        if change.apply(&mut catalog, &mut ids)? {
            if self.changes.len() >= MAX_SAVED_CHANGES {
                return Err(limit(
                    "Asset view preset journal exceeds 1024 saved changes",
                ));
            }
            self.revision = catalog.revision;
            self.changes.push(change);
        }
        Ok((self, catalog))
    }

    pub fn is_append_of(&self, previous: &Self) -> Result<bool> {
        previous.catalog()?;
        self.catalog()?;
        Ok(self.revision > previous.revision
            && self.presets.starts_with(&previous.presets)
            && self.changes.starts_with(&previous.changes)
            && (previous.changes.is_empty() || self.presets == previous.presets))
    }
}
