//! Exact, reviewed relink of a registered source binding within one project.
use super::{edit::ProjectRead, *};

pub const REVIEW: &str = "assets.relink.review";
pub const APPLY: &str = "assets.relink";

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewInput {
    pub source_id: EntityId,
    pub candidate_asset_id: String,
    pub revision: Revision,
}
impl ReviewInput {
    pub fn validate(&self) -> Result<()> {
        validate_id(&self.candidate_asset_id)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApplyInput {
    pub source_id: EntityId,
    pub candidate_asset_id: String,
    pub review_sha256: String,
}
impl ApplyInput {
    pub fn validate(&self) -> Result<()> {
        validate_id(&self.candidate_asset_id)?;
        if self.review_sha256.len() != 64
            || !self
                .review_sha256
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        {
            return Err(invalid("Relink review digest must be lowercase SHA-256"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Review {
    #[schemars(extend("const" = 1))]
    pub schema_version: u32,
    pub project_id: ProjectId,
    pub revision: Revision,
    pub source_id: EntityId,
    pub original_asset_id: String,
    pub candidate_asset_id: String,
    pub stream_index: u32,
    pub media_kind: TrackKind,
    pub content_sha256: String,
    pub probe_sha256: String,
    #[schemars(length(max = 128), extend("uniqueItems" = true))]
    pub affected_clip_ids: Vec<EntityId>,
    pub review_sha256: String,
}
impl Review {
    pub fn approval(&self) -> ApplyInput {
        ApplyInput {
            source_id: self.source_id.clone(),
            candidate_asset_id: self.candidate_asset_id.clone(),
            review_sha256: self.review_sha256.clone(),
        }
    }
}

fn registered<R: ProjectRead>(
    read: &R,
    source_id: &EntityId,
) -> Result<(EntityEnvelope, SourceBinding)> {
    let entity = read.entity(source_id)?;
    entity.semantics()?;
    let binding = entity.payload("source_binding")?;
    if !matches!(binding, SourceBinding::Registered { .. }) {
        return Err(invalid("Only a registered source can be relinked"));
    }
    Ok((entity, binding))
}

/// Determine the frozen physical index without passing an original path to the engine.
pub fn stream_index<R: ProjectRead>(read: &R, source_id: &EntityId) -> Result<u32> {
    match registered(read, source_id)?.1 {
        SourceBinding::Registered { stream_index, .. } => Ok(stream_index),
        _ => Err(invalid("Only a registered source can be relinked")),
    }
}

pub fn review<R: ProjectRead>(
    read: &R,
    input: &ReviewInput,
    candidate: &SourceBinding,
    candidate_record_sha256: &str,
) -> Result<Review> {
    input.validate()?;
    let header = read.header();
    if header.revision != input.revision {
        return Err(DomainError::new(
            "STALE_REVISION",
            "The project changed before the relink review",
        ));
    }
    let (entity, original) = registered(read, &input.source_id)?;
    let SourceBinding::Registered {
        asset_id,
        content_sha256,
        probe_sha256,
        stream_index,
        media_kind,
        ..
    } = original
    else {
        return Err(invalid("Only a registered source can be relinked"));
    };
    let SourceBinding::Registered {
        asset_id: candidate_id,
        content_sha256: candidate_content,
        probe_sha256: candidate_probe,
        stream_index: candidate_index,
        media_kind: candidate_kind,
        ..
    } = candidate
    else {
        return Err(invalid("Choose a registered candidate source"));
    };
    if *candidate_id != input.candidate_asset_id || *candidate_id == asset_id {
        return Err(invalid(
            "Select a different registered asset as the relink candidate",
        ));
    }
    if *candidate_content != content_sha256
        || *candidate_probe != probe_sha256
        || *candidate_index != stream_index
        || *candidate_kind != media_kind
    {
        return Err(DomainError::new(
            "RELINK_MISMATCH",
            "Candidate bytes, probe or physical stream differ from the retained original",
        ));
    }

    let mut affected_clip_ids = read.source_clip_ids(&input.source_id, MAX_CHANGES)?;
    affected_clip_ids.extend(read.dependents(&input.source_id, MAX_CHANGES)?);
    affected_clip_ids.sort_unstable();
    affected_clip_ids.dedup();
    if affected_clip_ids.len() > MAX_CHANGES {
        return Err(limit("Relink clip scope exceeds its finite budget"));
    }
    for id in &affected_clip_ids {
        let dependent = read.entity(id)?;
        dependent.semantics()?;
        let clip: Clip = dependent.payload("clip")?;
        if clip.source_id != input.source_id {
            return Err(DomainError::new(
                "UNSUPPORTED_SEMANTIC_NODE",
                "A retained dependent uses an unsupported source relation",
            ));
        }
    }
    let mut result = Review {
        schema_version: 1,
        project_id: header.id.clone(),
        revision: header.revision,
        source_id: input.source_id.clone(),
        original_asset_id: asset_id,
        candidate_asset_id: candidate_id.clone(),
        stream_index,
        media_kind,
        content_sha256,
        probe_sha256,
        affected_clip_ids,
        review_sha256: String::new(),
    };
    let proof = serde_json::to_vec(&(
        &result,
        hash(entity.bytes()?.as_bytes()),
        candidate_record_sha256,
    ))
    .map_err(|error| invalid(error.to_string()))?;
    result.review_sha256 = hash(&proof);
    Ok(result)
}
