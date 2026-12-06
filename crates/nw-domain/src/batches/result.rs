//! Accepted batch members, execution results and aggregate report counts.
use super::{
    BatchPlan, FolderIntakeFailures, MAX_BATCH_ITEMS, exact_count, identifier,
    report_counts::{Outcome, OutcomeCounts},
};
use crate::{DomainError, Result, mux::CleanAction};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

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
