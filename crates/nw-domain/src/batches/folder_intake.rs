//! Retained folder requests and intake results for batch review.
use super::{
    BatchPlanReview, ExtractSelector, FailurePolicy, UnresolvedPolicy, identifier, sha,
    valid_error_code,
};
use crate::{
    DomainError, Result, execution::CleanupLimits, file_times::FileTimeRequest, mux::CleanIntent,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CleanFolderBatchInput {
    #[serde(
        default,
        skip_serializing_if = "crate::plans::CollisionPolicy::is_no_replace"
    )]
    pub overwrite: crate::plans::CollisionPolicy,
    pub snapshot_id: String,
    pub snapshot_hash: String,
    pub output_root: String,
    /// Preserve the snapshot's relative paths within the existing output tree.
    #[serde(default)]
    pub output_layout: FolderOutputLayout,
    #[serde(default)]
    pub copy_companions: bool,
    pub intent: CleanIntent,
    pub file_times: FileTimeRequest,
    pub execution_limits: CleanupLimits,
    pub failure_policy: FailurePolicy,
    pub unresolved_policy: UnresolvedPolicy,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FolderOutputLayout {
    #[default]
    Indexed,
    PreserveTree,
}
impl CleanFolderBatchInput {
    pub fn validate(&self) -> Result<()> {
        if self.copy_companions && self.output_layout != FolderOutputLayout::PreserveTree {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "Companion copy uses the preserved source folder layout",
            )
            .field("output_layout"));
        }
        validate_folder_reference(&self.snapshot_id, &self.snapshot_hash, &self.output_root)
    }
}

pub fn validate_folder_reference(
    snapshot_id: &str,
    snapshot_hash: &str,
    output_root: &str,
) -> Result<()> {
    if !identifier(snapshot_id) || !sha(snapshot_hash) {
        return Err(DomainError::new(
            "VALIDATION_ERROR",
            "Folder batch review requires a retained snapshot ID and SHA-256",
        ));
    }
    if output_root.is_empty() || output_root.len() > 4096 {
        return Err(DomainError::new(
            "VALIDATION_ERROR",
            "Folder batch review needs a bounded native output directory",
        )
        .field("output_root"));
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExtractFolderBatchInput {
    pub snapshot_id: String,
    pub snapshot_hash: String,
    pub output_root: String,
    pub selector: ExtractSelector,
    pub failure_policy: FailurePolicy,
}

impl ExtractFolderBatchInput {
    pub fn validate(&self) -> Result<()> {
        validate_folder_reference(&self.snapshot_id, &self.snapshot_hash, &self.output_root)?;
        self.selector.validate()
    }
}

/// Probe or admission failures in the original folder snapshot have no child job.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FolderIntakeFailures {
    pub snapshot_id: String,
    pub snapshot_hash: String,
    pub failures: Vec<FolderIntakeFailure>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FolderIntakeFailure {
    /// Zero-based row within the authorized retained snapshot.
    pub index: u32,
    pub outcome: crate::ingest::FolderEntryOutcome,
    pub error_code: String,
}

impl FolderIntakeFailures {
    pub fn from_snapshot(snapshot: &crate::ingest::FolderSnapshot) -> Result<Option<Self>> {
        use crate::ingest::FolderEntryOutcome::{ProbeFailed, Rejected};
        let failures = snapshot
            .entries
            .iter()
            .filter(|entry| matches!(entry.outcome, ProbeFailed | Rejected))
            .map(|entry| {
                let error = entry.error.as_ref().ok_or_else(|| {
                    DomainError::new(
                        "INVALID_RECORD",
                        "An unsuccessful intake row needs its original error",
                    )
                })?;
                Ok(FolderIntakeFailure {
                    index: entry.index,
                    outcome: entry.outcome,
                    error_code: error.code.clone(),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok((!failures.is_empty()).then(|| Self {
            snapshot_id: snapshot.id.clone(),
            snapshot_hash: snapshot.hash.clone(),
            failures,
        }))
    }

    pub(super) fn validate(&self) -> Result<()> {
        use crate::ingest::{
            FolderEntryOutcome::{ProbeFailed, Rejected},
            MAX_FOLDER_ENTRIES,
        };
        if !identifier(&self.snapshot_id)
            || !sha(&self.snapshot_hash)
            || self.failures.is_empty()
            || self.failures.len() > MAX_FOLDER_ENTRIES
            || self
                .failures
                .windows(2)
                .any(|entries| entries[0].index >= entries[1].index)
            || self.failures.iter().any(|entry| {
                entry.index as usize >= MAX_FOLDER_ENTRIES
                    || !matches!(entry.outcome, ProbeFailed | Rejected)
                    || !valid_error_code(&entry.error_code)
            })
        {
            return Err(DomainError::new(
                "INVALID_RECORD",
                "Invalid frozen folder intake outcomes",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct FolderBatchExclusion {
    /// Zero-based row in the retained folder snapshot.
    pub index: u32,
    pub outcome: crate::ingest::FolderEntryOutcome,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct FolderBatchReview {
    pub snapshot_id: String,
    pub snapshot_hash: String,
    pub excluded: Vec<FolderBatchExclusion>,
    pub plan: BatchPlanReview,
}
