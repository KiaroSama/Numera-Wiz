//! Explicit bounded media batches. Every candidate retains its own outcome and job.
mod report_counts;

use crate::{
    DomainError, Result,
    commands::CleanInput,
    execution::CleanupLimits,
    file_times::FileTimeRequest,
    mux::{CleanAction, CleanIntent, Stream, StreamKind},
};
use report_counts::{Outcome, OutcomeCounts};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

pub const MAX_BATCH_ITEMS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FailurePolicy {
    RejectAll,
    ContinueWithRejected,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UnresolvedPolicy {
    Reject,
    PerFileNoMatch,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UnresolvedIndex {
    pub kind: crate::mux::StreamKind,
    pub source_index: u32,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ItemInput {
    pub asset_id: String,
    pub output: String,
}

fn valid_batch_items<'a>(items: impl ExactSizeIterator<Item = &'a ItemInput>) -> Result<()> {
    if !(1..=MAX_BATCH_ITEMS).contains(&items.len()) {
        return Err(DomainError::new(
            "VALIDATION_ERROR",
            "A media batch requires 1-64 explicit candidates",
        ));
    }
    let mut outputs = BTreeSet::new();
    for item in items {
        let name = item.output.rsplit(['/', '\\']).next().unwrap_or("");
        if !identifier(&item.asset_id)
            || name.is_empty()
            || name.len() > 1024
            || item.output.len() > 16384
            || !outputs.insert(&item.output)
        {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "Batch candidates need valid asset IDs and distinct bounded output paths",
            ));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CleanBatchInput {
    pub items: Vec<ItemInput>,
    pub intent: CleanIntent,
    pub file_times: FileTimeRequest,
    pub execution_limits: CleanupLimits,
    pub failure_policy: FailurePolicy,
    pub unresolved_policy: UnresolvedPolicy,
}
impl CleanBatchInput {
    pub fn validate(&self) -> Result<()> {
        valid_batch_items(self.items.iter())?;
        self.execution_limits.validate()?;
        crate::mux::validate_intent(&self.intent)?;
        Ok(())
    }
    pub fn clean_input(&self, item: &ItemInput) -> CleanInput {
        CleanInput {
            asset_id: item.asset_id.clone(),
            output: item.output.clone(),
            intent: self.intent.clone(),
            file_times: self.file_times,
            execution_limits: self.execution_limits.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CleanFolderBatchInput {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExtractKind {
    Video,
    Audio,
    Subtitle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExtractSelector {
    pub kind: ExtractKind,
    /// One-based ordinal within the selected media type in original index order.
    pub ordinal: u32,
}
impl ExtractSelector {
    pub fn resolve(self, streams: &[Stream]) -> Result<u32> {
        self.validate()?;
        let kind = match self.kind {
            ExtractKind::Video => StreamKind::Video,
            ExtractKind::Audio => StreamKind::Audio,
            ExtractKind::Subtitle => StreamKind::Subtitle,
        };
        let mut eligible: Vec<_> = streams
            .iter()
            .filter(|stream| stream.kind == kind && !stream.attached_picture())
            .map(|stream| stream.index)
            .collect();
        eligible.sort_unstable();
        eligible
            .get(self.ordinal as usize - 1)
            .copied()
            .ok_or_else(|| {
                DomainError::new(
                    "STREAM_NOT_FOUND",
                    "This asset does not have the selected track",
                )
            })
    }

    fn validate(self) -> Result<()> {
        if !(1..=256).contains(&self.ordinal) {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "The track ordinal must be between 1 and 256",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExtractBatchItem {
    pub target: ItemInput,
    pub selector: ExtractSelector,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExtractBatchInput {
    pub items: Vec<ExtractBatchItem>,
    pub failure_policy: FailurePolicy,
}
impl ExtractBatchInput {
    pub fn validate(&self) -> Result<()> {
        valid_batch_items(self.items.iter().map(|item| &item.target))?;
        for item in &self.items {
            item.selector.validate()?;
        }
        Ok(())
    }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewedExtraction {
    pub selector: ExtractSelector,
    pub source_index: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanReference {
    pub id: String,
    pub hash: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlannedItem {
    pub index: u32,
    pub asset_id: String,
    pub source_sha256: String,
    pub source_bytes: String,
    pub output_name: String,
    pub requested_output: String,
    pub plan: Option<PlanReference>,
    pub action: Option<CleanAction>,
    pub error: Option<DomainError>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub companion: Option<crate::ingest::FolderCompanionSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extraction: Option<ReviewedExtraction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packet_cut: Option<crate::time::TimeRange>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BatchPlan {
    pub schema_version: u32,
    pub id: String,
    pub creator: String,
    pub data_root: String,
    pub hash: String,
    pub created_at: String,
    pub expires_at: String,
    pub failure_policy: FailurePolicy,
    pub unresolved_policy: UnresolvedPolicy,
    pub unresolved: Vec<UnresolvedIndex>,
    pub items: Vec<PlannedItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_intake: Option<FolderIntakeFailures>,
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

    fn validate(&self) -> Result<()> {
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

fn valid_error_code(code: &str) -> bool {
    !code.is_empty()
        && code.len() <= 128
        && code.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
}
fn sha(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
fn exact_count(value: &str) -> bool {
    value
        .parse::<u64>()
        .is_ok_and(|number| number.to_string() == value)
}
impl BatchPlan {
    pub fn digest(&self) -> Result<String> {
        if self.schema_version != 1
            || !identifier(&self.id)
            || self.creator.is_empty()
            || self.data_root.is_empty()
            || self.items.is_empty()
            || self.items.len() > MAX_BATCH_ITEMS
            || !exact_count(&self.created_at)
            || !exact_count(&self.expires_at)
        {
            return Err(DomainError::new(
                "INVALID_PLAN",
                "Invalid cleanup batch identity/version/bounds",
            ));
        }
        if let Some(intake) = &self.folder_intake {
            intake.validate()?;
            if self.failure_policy != FailurePolicy::ContinueWithRejected
                || self.items.len() + intake.failures.len() > MAX_BATCH_ITEMS
            {
                return Err(DomainError::new(
                    "INVALID_PLAN",
                    "A continued folder batch requires its bounded intake failures",
                ));
            }
        }
        let encoded_len = serde_json::to_vec(self)
            .map_err(|_| DomainError::new("INVALID_PLAN", "Cannot encode batch record"))?
            .len();
        if encoded_len
            .saturating_sub(self.hash.len())
            .saturating_add(64)
            > 224 * 1024
        {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Private batch proposal exceeds its bounded record budget",
            ));
        }
        if self.unresolved.len() > 512 {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Unresolved selector manifest exceeds its bound",
            ));
        }
        let mut unresolved = BTreeSet::new();
        for index in &self.unresolved {
            let kind = match index.kind {
                crate::mux::StreamKind::Audio => 0,
                crate::mux::StreamKind::Subtitle => 1,
                _ => {
                    return Err(DomainError::new(
                        "INVALID_PLAN",
                        "Unresolved selectors must declare audio/subtitle kind",
                    ));
                }
            };
            if !unresolved.insert((kind, index.source_index)) {
                return Err(DomainError::new(
                    "INVALID_PLAN",
                    "Unresolved selector manifest contains duplicates",
                ));
            }
        }
        let mut plans = BTreeSet::new();
        for (index, item) in self.items.iter().enumerate() {
            if item.index as usize != index
                || !identifier(&item.asset_id)
                || !sha(&item.source_sha256)
                || !exact_count(&item.source_bytes)
                || item.requested_output.is_empty()
                || item.requested_output.len() > 16384
                || item.output_name.is_empty()
                || item.output_name.len() > 1024
                || item.output_name.contains(['/', '\\'])
            {
                return Err(DomainError::new(
                    "INVALID_PLAN",
                    "Invalid batch candidate identity or outcome",
                ));
            }
            match (&item.plan, &item.action, &item.error) {
                (Some(plan), Some(_), None)
                    if identifier(&plan.id) && sha(&plan.hash) && plans.insert(&plan.id) => {}
                (None, None, Some(error))
                    if valid_error_code(&error.code)
                        && error.message.len() <= 2048
                        && error.field.as_ref().is_none_or(|field| field.len() <= 256) => {}
                _ => {
                    return Err(DomainError::new(
                        "INVALID_PLAN",
                        "Each batch candidate needs exactly one frozen plan or rejection",
                    ));
                }
            }
            if let Some(extraction) = item.extraction {
                extraction.selector.validate()?;
                if extraction.source_index.is_some() != item.plan.is_some()
                    || (item.plan.is_some() && item.action != Some(CleanAction::Remux))
                {
                    return Err(DomainError::new(
                        "INVALID_PLAN",
                        "Batch extraction disagrees with the reviewed stream-copy outcome",
                    ));
                }
            }
            if let Some(companion) = &item.companion
                && (!identifier(&companion.snapshot_id)
                    || companion.index as usize >= crate::ingest::MAX_FOLDER_ENTRIES
                    || item.extraction.is_some()
                    || item.packet_cut.is_some()
                    || item.plan.is_some() && item.action != Some(CleanAction::CopyUnchanged))
            {
                return Err(DomainError::new(
                    "INVALID_PLAN",
                    "Companion batch members use a retained folder byte-copy plan",
                ));
            }
        }
        if self.items.iter().any(|item| item.packet_cut.is_some()) {
            let mut ranges = Vec::with_capacity(self.items.len());
            let source = &self.items[0];
            for item in &self.items {
                let range = item.packet_cut.ok_or_else(|| {
                    DomainError::new(
                        "INVALID_PLAN",
                        "Packet split batches require an interval for every destination",
                    )
                })?;
                if item.asset_id != source.asset_id
                    || item.source_sha256 != source.source_sha256
                    || item.source_bytes != source.source_bytes
                    || item.extraction.is_some()
                    || (item.plan.is_some() && item.action != Some(CleanAction::Remux))
                {
                    return Err(DomainError::new(
                        "INVALID_PLAN",
                        "Each packet split member must use the same original source and copy policy",
                    ));
                }
                ranges.push(range);
            }
            if self.failure_policy != FailurePolicy::RejectAll
                || self.unresolved_policy != UnresolvedPolicy::Reject
                || !self.unresolved.is_empty()
            {
                return Err(DomainError::new(
                    "INVALID_PLAN",
                    "A packet split requires every destination to be eligible",
                ));
            }
            crate::packet_cut::validate_ranges(ranges.into_iter())?;
        }
        let semantic_items = self.items.iter().map(|item| {
            let mut semantic = serde_json::json!({
                "index":item.index,"source_sha256":item.source_sha256,"source_bytes":item.source_bytes,
                "output":item.requested_output,"action":item.action,
                "plan_hash":item.plan.as_ref().map(|plan| &plan.hash),
                "error_code":item.error.as_ref().map(|error| &error.code),
            });
            if let Some(extraction) = item.extraction {
                semantic["extraction"] = serde_json::json!(extraction);
            }
            if let Some(range) = item.packet_cut {
                semantic["packet_cut"] = serde_json::json!(range);
            }
            if let Some(companion) = &item.companion {
                semantic["companion"] = serde_json::json!(companion);
            }
            semantic
        }).collect::<Vec<_>>();
        let semantics = (
            self.schema_version,
            &self.data_root,
            self.failure_policy,
            self.unresolved_policy,
            &self.unresolved,
            semantic_items,
        );
        let bytes = match &self.folder_intake {
            Some(intake) => serde_json::to_vec(&(semantics, intake)),
            None => serde_json::to_vec(&semantics),
        }
        .map_err(|_| DomainError::new("INVALID_PLAN", "Cannot encode cleanup batch semantics"))?;
        if bytes.len() > 224 * 1024 {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Cleanup batch plan exceeds its bounded record budget",
            ));
        }
        Ok(hex::encode(Sha256::digest(bytes)))
    }
    pub fn validate_hash(&self) -> Result<()> {
        if self.digest()? != self.hash {
            return Err(DomainError::new(
                "INVALID_PLAN",
                "Cleanup batch plan hash differs from its frozen candidates",
            ));
        }
        Ok(())
    }
    pub fn admits_submission(&self) -> Result<()> {
        self.validate_hash()?;
        if self.unresolved_policy == UnresolvedPolicy::Reject && !self.unresolved.is_empty() {
            return Err(DomainError::new(
                "UNRESOLVED_SOURCE_INDEX",
                "A requested original index matches no eligible stream in this batch; review an explicit per-file no-match policy",
            ));
        }
        if self.failure_policy == FailurePolicy::RejectAll
            && self.items.iter().any(|item| item.error.is_some())
        {
            return Err(DomainError::new(
                "BATCH_REJECTED",
                "Batch preview has rejected candidates; choose an explicit continue policy or review corrected candidates",
            ));
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlannedItemView {
    pub index: u32,
    pub asset_id: String,
    pub source_sha256: String,
    pub source_bytes: String,
    pub output_name: String,
    pub output_path: Option<String>,
    pub plan: Option<PlanReference>,
    pub action: Option<CleanAction>,
    pub error: Option<crate::views::ErrorView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub companion: Option<crate::ingest::FolderCompanionSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extraction: Option<ReviewedExtraction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packet_cut: Option<crate::time::TimeRange>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BatchPlanReview {
    pub schema_version: u32,
    pub id: String,
    pub hash: String,
    pub created_at: String,
    pub expires_at: String,
    pub failure_policy: FailurePolicy,
    pub unresolved_policy: UnresolvedPolicy,
    pub unresolved: Vec<UnresolvedIndex>,
    pub items: Vec<PlannedItemView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_intake: Option<FolderIntakeFailures>,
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
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SubmitBatchInput {
    pub plan_id: String,
    pub plan_hash: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BatchMember {
    pub index: u32,
    pub job_id: Option<String>,
}
#[derive(Debug, Clone)]
pub struct CancelMember {
    pub job_id: String,
    pub expected_state: crate::records::JobState,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Batch {
    pub schema_version: u32,
    pub id: String,
    pub creator: String,
    pub plan_id: String,
    pub plan_hash: String,
    pub members: Vec<BatchMember>,
    pub accepted_at: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BatchSummary {
    pub id: String,
    pub plan_id: String,
    pub total: usize,
    pub accepted_at: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CleanupOutcome {
    Remuxed,
    CopiedUnchanged,
    SkippedNoAudioMatch,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ItemResult {
    pub index: u32,
    pub asset_id: String,
    pub output_name: String,
    pub job_id: Option<String>,
    pub state: Option<crate::records::JobState>,
    pub action: Option<CleanAction>,
    pub artifact_id: Option<String>,
    pub source_bytes: String,
    pub output_bytes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanup_outcome: Option<CleanupOutcome>,
    pub error: Option<crate::views::ErrorView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub companion: Option<crate::ingest::FolderCompanionSource>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct MediaResultCounts {
    pub remuxed: usize,
    pub copied_unchanged: usize,
    pub skipped_no_audio_match: usize,
    pub other_skipped: usize,
    pub failed: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct CompanionResultCounts {
    pub total: usize,
    pub copied: usize,
    pub skipped: usize,
    pub failed: usize,
    pub cancelled: usize,
    pub interrupted: usize,
    pub successful_input_bytes: String,
    pub successful_output_bytes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BatchResult {
    pub schema_version: u32,
    pub id: String,
    pub plan_id: String,
    pub plan_hash: String,
    pub total: usize,
    pub finished: usize,
    pub succeeded: usize,
    pub skipped: usize,
    pub failed: usize,
    pub cancelled: usize,
    pub interrupted: usize,
    pub complete: bool,
    pub outcome: String,
    pub successful_video_input_bytes: String,
    pub successful_video_output_bytes: String,
    pub successful_video_size_delta_bytes: String,
    #[serde(default)]
    pub media: MediaResultCounts,
    #[serde(default)]
    pub companions: CompanionResultCounts,
    pub items: Vec<ItemResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_intake: Option<FolderIntakeFailures>,
}
impl BatchResult {
    pub fn finish_counts(&mut self) -> Result<()> {
        let intake_failures = if let Some(intake) = &self.folder_intake {
            intake.validate()?;
            intake.failures.len()
        } else {
            0
        };
        if self.total != self.items.len() + intake_failures
            || self.total == 0
            || self.total > MAX_BATCH_ITEMS
        {
            return Err(DomainError::new(
                "INVALID_BATCH",
                "Batch result must retain every bounded candidate",
            ));
        }
        self.finished = intake_failures;
        self.succeeded = 0;
        self.skipped = 0;
        self.failed = intake_failures;
        self.cancelled = 0;
        self.interrupted = 0;
        let mut input = 0u128;
        let mut output = 0u128;
        let mut companion_input = 0u128;
        let mut companion_output = 0u128;
        let mut counts = OutcomeCounts::default();
        let mut companions = CompanionResultCounts::default();
        for item in &self.items {
            let companion = item.companion.is_some();
            companions.total += usize::from(companion);
            if item.state.is_none() && item.error.is_none() {
                return Err(DomainError::new(
                    "INVALID_BATCH",
                    "A candidate without a job must retain its typed rejection",
                ));
            }
            let state = item.state.as_ref();
            if state.is_none_or(crate::records::JobState::terminal) {
                self.finished += 1;
            }
            match state {
                Some(crate::records::JobState::Succeeded) => {
                    self.succeeded += 1;
                    let source_bytes = item.source_bytes.parse::<u64>().map_err(|_| {
                        DomainError::new("INVALID_BATCH", "Invalid successful input size")
                    })?;
                    let output_bytes = item
                        .output_bytes
                        .as_ref()
                        .and_then(|bytes| bytes.parse::<u64>().ok())
                        .ok_or_else(|| {
                            DomainError::new(
                                "INVALID_BATCH",
                                "Successful batch member has no verified output size",
                            )
                        })?;
                    if companion {
                        counts.record(Outcome::CompanionCopied);
                        companion_input += u128::from(source_bytes);
                        companion_output += u128::from(output_bytes);
                    } else {
                        input += u128::from(source_bytes);
                        output += u128::from(output_bytes);
                        match item.cleanup_outcome {
                            Some(CleanupOutcome::Remuxed) => counts.record(Outcome::Remuxed),
                            Some(CleanupOutcome::CopiedUnchanged) => {
                                counts.record(Outcome::CopiedUnchanged);
                            }
                            _ => (),
                        }
                    }
                }
                Some(crate::records::JobState::Skipped) => {
                    self.skipped += 1;
                    counts.record(if companion {
                        Outcome::CompanionSkipped
                    } else if item.cleanup_outcome == Some(CleanupOutcome::SkippedNoAudioMatch) {
                        Outcome::NoAudioMatch
                    } else {
                        Outcome::Skipped
                    });
                }
                Some(crate::records::JobState::Failed) | None => {
                    self.failed += 1;
                    counts.record(if companion {
                        Outcome::CompanionFailed
                    } else {
                        Outcome::Failed
                    });
                }
                Some(crate::records::JobState::Cancelled) => {
                    self.cancelled += 1;
                    companions.cancelled += usize::from(companion);
                }
                Some(crate::records::JobState::Interrupted) => {
                    self.interrupted += 1;
                    companions.interrupted += usize::from(companion);
                }
                _ => {}
            }
        }
        self.complete = self.finished == self.total;
        self.outcome = if !self.complete {
            "running"
        } else if self.failed > 0 || self.cancelled > 0 || self.interrupted > 0 {
            "partial_failure"
        } else {
            "completed"
        }
        .into();
        self.successful_video_input_bytes = input.to_string();
        self.successful_video_output_bytes = output.to_string();
        self.successful_video_size_delta_bytes = (output as i128 - input as i128).to_string();
        self.media = MediaResultCounts {
            remuxed: counts.remuxed,
            copied_unchanged: counts.copied_unchanged,
            skipped_no_audio_match: counts.no_audio_match,
            other_skipped: counts.skipped,
            failed: counts.failed,
        };
        companions.copied = counts.companion_copied;
        companions.skipped = counts.companion_skipped;
        companions.failed = counts.companion_failed;
        companions.successful_input_bytes = companion_input.to_string();
        companions.successful_output_bytes = companion_output.to_string();
        self.companions = companions;
        Ok(())
    }
}

impl Batch {
    pub fn validate(&self, plan: &BatchPlan) -> Result<()> {
        plan.validate_hash()?;
        if self.schema_version != 1
            || !identifier(&self.id)
            || self.creator.is_empty()
            || self.plan_id != plan.id
            || self.plan_hash != plan.hash
            || self.members.len() != plan.items.len()
            || !exact_count(&self.accepted_at)
        {
            return Err(DomainError::new(
                "INVALID_BATCH",
                "Batch identity does not match its frozen plan",
            ));
        }
        let mut jobs = BTreeSet::new();
        for (member, item) in self.members.iter().zip(&plan.items) {
            if member.index != item.index {
                return Err(DomainError::new(
                    "INVALID_BATCH",
                    "Batch candidate order changed",
                ));
            }
            match (&member.job_id, &item.plan) {
                (Some(id), Some(_)) if identifier(id) && jobs.insert(id) => {}
                (None, None) => {}
                _ => {
                    return Err(DomainError::new(
                        "INVALID_BATCH",
                        "Batch member/job mapping is incomplete or duplicated",
                    ));
                }
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn result() -> BatchResult {
        let items = [
            (None, "1000", None),
            (Some(crate::records::JobState::Succeeded), "100", Some("40")),
            (Some(crate::records::JobState::Failed), "9000000", None),
            (Some(crate::records::JobState::Skipped), "7000000", None),
            (Some(crate::records::JobState::Cancelled), "2000000", None),
            (Some(crate::records::JobState::Interrupted), "3000000", None),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, (state, source, output))| ItemResult {
            index: index as u32,
            asset_id: format!("asset-{index}"),
            output_name: format!("output-{index}.mkv"),
            job_id: state.as_ref().map(|_| format!("job-{index}")),
            state,
            action: None,
            artifact_id: output.map(|_| format!("job-{index}")),
            source_bytes: source.into(),
            output_bytes: output.map(String::from),
            cleanup_outcome: match index {
                1 => Some(CleanupOutcome::Remuxed),
                3 => Some(CleanupOutcome::SkippedNoAudioMatch),
                _ => None,
            },
            companion: None,
            error: if index == 0 {
                Some(crate::views::ErrorView {
                    code: "INCOMPATIBLE_PRESERVATION".into(),
                    message: None,
                    retryable: false,
                })
            } else {
                None
            },
        })
        .collect::<Vec<_>>();
        BatchResult {
            schema_version: 1,
            id: "batch".into(),
            plan_id: "plan".into(),
            plan_hash: "ab".repeat(32),
            total: items.len(),
            finished: 0,
            succeeded: 0,
            skipped: 0,
            failed: 0,
            cancelled: 0,
            interrupted: 0,
            complete: false,
            outcome: String::new(),
            successful_video_input_bytes: String::new(),
            successful_video_output_bytes: String::new(),
            successful_video_size_delta_bytes: String::new(),
            media: MediaResultCounts::default(),
            companions: CompanionResultCounts::default(),
            items,
            folder_intake: None,
        }
    }
    #[test]
    fn every_terminal_candidate_finishes_but_only_verified_success_changes_size_totals() {
        let mut batch = result();
        batch.finish_counts().unwrap();
        assert_eq!(
            (
                batch.finished,
                batch.succeeded,
                batch.failed,
                batch.skipped,
                batch.cancelled,
                batch.interrupted
            ),
            (6, 1, 2, 1, 1, 1)
        );
        assert_eq!(batch.successful_video_input_bytes, "100");
        assert_eq!(batch.successful_video_output_bytes, "40");
        assert_eq!(batch.successful_video_size_delta_bytes, "-60");
        assert_eq!(batch.media.remuxed, 1);
        assert_eq!(batch.media.skipped_no_audio_match, 1);
        assert_eq!(batch.media.other_skipped, 0);
        assert_eq!(batch.media.failed, 2);
        assert_eq!(batch.companions.successful_output_bytes, "0");
        assert_eq!(batch.outcome, "partial_failure");
        batch.finish_counts().unwrap();
        assert_eq!(
            batch.finished, 6,
            "Inspection never accumulates repeated counts"
        );
        batch.folder_intake = Some(FolderIntakeFailures {
            snapshot_id: "folder-snapshot".into(),
            snapshot_hash: "cd".repeat(32),
            failures: vec![FolderIntakeFailure {
                index: 2,
                outcome: crate::ingest::FolderEntryOutcome::ProbeFailed,
                error_code: "PROBE_FAILED".into(),
            }],
        });
        batch.total += 1;
        batch.finish_counts().unwrap();
        assert_eq!((batch.finished, batch.failed, batch.succeeded), (7, 3, 1));
        assert_eq!(batch.successful_video_size_delta_bytes, "-60");
        batch.items[1].output_bytes = None;
        assert!(
            batch.finish_counts().is_err(),
            "Success cannot lack verified output bytes"
        );
    }
    #[test]
    fn rejected_candidates_require_an_explicit_continue_policy() {
        let mut plan = BatchPlan {
            schema_version: 1,
            id: "plan".into(),
            creator: "operator".into(),
            data_root: "root".into(),
            hash: String::new(),
            created_at: "100".into(),
            expires_at: "200".into(),
            failure_policy: FailurePolicy::RejectAll,
            unresolved_policy: UnresolvedPolicy::Reject,
            unresolved: Vec::new(),
            folder_intake: None,
            items: vec![PlannedItem {
                companion: None,
                index: 0,
                asset_id: "asset".into(),
                source_sha256: "ab".repeat(32),
                source_bytes: "100".into(),
                output_name: "output.mkv".into(),
                requested_output: "/exports/output.mkv".into(),
                plan: None,
                action: None,
                error: Some(DomainError::new(
                    "INCOMPATIBLE_PRESERVATION",
                    "Explicit rejected candidate",
                )),
                extraction: None,
                packet_cut: None,
            }],
        };
        plan.hash = plan.digest().unwrap();
        assert_eq!(plan.admits_submission().unwrap_err().code, "BATCH_REJECTED");
        let before = plan.hash.clone();
        plan.failure_policy = FailurePolicy::ContinueWithRejected;
        plan.hash = plan.digest().unwrap();
        assert_ne!(plan.hash, before);
        plan.admits_submission().unwrap();
        let semantic = plan.hash.clone();
        plan.creator = "another-planner".into();
        plan.items[0].asset_id = "another-registration".into();
        plan.items[0].error.as_mut().unwrap().message =
            "Redacted or translated display text".into();
        assert_eq!(
            plan.digest().unwrap(),
            semantic,
            "Creation and display audit does not change batch execution identity"
        );
        let mut raw = serde_json::to_value(&plan).unwrap();
        assert!(raw.get("folder_intake").is_none());
        assert!(raw["items"][0].get("extraction").is_none());
        assert_eq!(
            serde_json::from_value::<BatchPlan>(raw.clone())
                .unwrap()
                .digest()
                .unwrap(),
            semantic,
        );
        raw["items"][0]["future_selection"] = true.into();
        assert!(serde_json::from_value::<BatchPlan>(raw).is_err());
        plan.items[0].extraction = Some(ReviewedExtraction {
            selector: ExtractSelector {
                kind: ExtractKind::Audio,
                ordinal: 2,
            },
            source_index: None,
        });
        assert_ne!(plan.digest().unwrap(), semantic);
        plan.items[0].extraction.as_mut().unwrap().source_index = Some(0);
        assert_eq!(plan.digest().unwrap_err().code, "INVALID_PLAN");
        plan.items[0].extraction = None;
        plan.unresolved.push(UnresolvedIndex {
            kind: crate::mux::StreamKind::Audio,
            source_index: 0,
        });
        plan.hash = plan.digest().unwrap();
        assert_eq!(
            plan.admits_submission().unwrap_err().code,
            "UNRESOLVED_SOURCE_INDEX"
        );
        let rejected_hash = plan.hash.clone();
        plan.unresolved_policy = UnresolvedPolicy::PerFileNoMatch;
        plan.hash = plan.digest().unwrap();
        assert_ne!(plan.hash, rejected_hash);
        plan.admits_submission().unwrap();
        assert_eq!(
            plan.unresolved[0].source_index, 0,
            "Original index zero is never a sentinel"
        );
        plan.folder_intake = Some(FolderIntakeFailures {
            snapshot_id: "folder-snapshot".into(),
            snapshot_hash: "cd".repeat(32),
            failures: vec![FolderIntakeFailure {
                index: 2,
                outcome: crate::ingest::FolderEntryOutcome::ProbeFailed,
                error_code: "PROBE_FAILED".into(),
            }],
        });
        assert_eq!(plan.validate_hash().unwrap_err().code, "INVALID_PLAN");
        plan.hash = plan.digest().unwrap();
        plan.admits_submission().unwrap();
        plan.folder_intake.as_mut().unwrap().failures[0].error_code = "VIDEO_REQUIRED".into();
        assert_eq!(plan.validate_hash().unwrap_err().code, "INVALID_PLAN");
    }
}
