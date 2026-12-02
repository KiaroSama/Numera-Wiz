//! Typed timeline clipboard and duplicate contracts.
use super::*;
use crate::time::TimeRange;

pub const COPY: &str = "clips.copy";
pub const APPLY_PICTURE_ATTRIBUTES: &str = "clips.attributes.apply";
pub const DUPLICATE: &str = "clips.duplicate";
pub(super) const MAX_CLIPS: usize = 64;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CopyInput {
    pub sequence_id: EntityId,
    pub revision: Revision,
    #[schemars(length(min = 1, max = 64), extend("uniqueItems" = true))]
    pub clip_ids: Vec<EntityId>,
    pub link_policy: LinkPolicy,
}
impl CopyInput {
    pub fn validate(&self) -> Result<()> {
        check_ids(&self.clip_ids)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DuplicateInput {
    pub sequence_id: EntityId,
    /// The earliest linked clip starts here. Other starts retain their exact offsets.
    pub sequence_start: Rational,
    #[schemars(length(min = 1, max = 64), extend("uniqueItems" = true))]
    pub clip_ids: Vec<EntityId>,
    pub link_policy: LinkPolicy,
    pub collision: String,
    /// When pasting, verify the captured source selection is still byte-identical.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clipboard_digest: Option<String>,
}
impl DuplicateInput {
    pub fn validate(&self) -> Result<()> {
        if self.collision != "reject" || self.sequence_start < Rational::ZERO {
            return Err(invalid(
                "Duplicate requires collision:reject and a nonnegative sequence start",
            ));
        }
        check_ids(&self.clip_ids)?;
        if let Some(digest) = &self.clipboard_digest {
            validate_digest(digest)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Capture {
    #[schemars(extend("const" = 1))]
    pub schema_version: u32,
    pub project_id: ProjectId,
    pub sequence_id: EntityId,
    pub source_revision: Revision,
    /// Explicit selection. The owner resolves its complete linked component on each use.
    #[schemars(length(min = 1, max = 64), extend("uniqueItems" = true))]
    pub clip_ids: Vec<EntityId>,
    #[schemars(length(min = 1, max = 64), extend("uniqueItems" = true))]
    pub linked_clip_ids: Vec<EntityId>,
    pub timeline_span: TimeRange,
    pub clipboard_digest: String,
}

impl Capture {
    pub fn paste(&self, project: &str, at: Rational) -> Result<DuplicateInput> {
        if self.schema_version != 1 || self.project_id.as_str() != project {
            return Err(invalid(
                "The timeline clipboard belongs to another project or schema",
            ));
        }
        check_ids(&self.linked_clip_ids)?;
        if !self
            .clip_ids
            .iter()
            .all(|id| self.linked_clip_ids.contains(id))
        {
            return Err(invalid("Clipboard does not include its explicit selection"));
        }
        self.timeline_span.validate()?;
        let input = DuplicateInput {
            sequence_id: self.sequence_id.clone(),
            sequence_start: at,
            clip_ids: self.clip_ids.clone(),
            link_policy: LinkPolicy::Expand,
            collision: "reject".into(),
            clipboard_digest: Some(self.clipboard_digest.clone()),
        };
        input.validate()?;
        Ok(input)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApplyPictureAttributes {
    pub source: Capture,
    pub target_clip_id: EntityId,
    #[schemars(length(min = 1, max = 4), extend("uniqueItems" = true))]
    pub effect_ids: Vec<EntityId>,
}

impl ApplyPictureAttributes {
    pub fn validate(&self) -> Result<()> {
        if self.source.clip_ids.len() != 1 || self.source.clip_ids.contains(&self.target_clip_id) {
            return Err(invalid(
                "Choose one captured source clip and a different target clip",
            ));
        }
        if !(1..=super::effects::MAX_EFFECTS).contains(&self.effect_ids.len())
            || self
                .effect_ids
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                != self.effect_ids.len()
        {
            return Err(invalid(
                "Choose one to four distinct source picture effects",
            ));
        }
        self.source.paste(
            self.source.project_id.as_str(),
            self.source.timeline_span.start,
        )?;
        Ok(())
    }
}

pub(super) fn check_ids(ids: &[EntityId]) -> Result<()> {
    if !(1..=MAX_CLIPS).contains(&ids.len()) {
        return Err(limit("Select one to sixty-four clips"));
    }
    if ids.iter().collect::<std::collections::BTreeSet<_>>().len() != ids.len() {
        return Err(invalid("Select each clipboard clip once"));
    }
    Ok(())
}

fn validate_digest(digest: &str) -> Result<()> {
    if digest.len() != 64
        || !digest
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    {
        return Err(invalid("Clipboard digest must be lowercase SHA-256"));
    }
    Ok(())
}
