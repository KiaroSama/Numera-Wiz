//! Shared native/browser batch controls; the owner owns all plans and jobs.
use crate::{Action, WizApp};
use eframe::egui;
use nw_domain::{
    batches::{
        BatchPlanReview, BatchResult, BatchSummary, CleanBatchInput, CleanFolderBatchInput,
        ExtractBatchInput, ExtractBatchItem, ExtractKind, ExtractSelector, FailurePolicy,
        FolderBatchExclusion, FolderBatchReview, ItemInput, UnresolvedPolicy,
    },
    ingest::FolderReview,
    views::{AssetSummary, SnapshotPage},
};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use web_time::Instant;

mod window;

fn plan_can_submit(plan: &BatchPlanReview) -> bool {
    (plan.failure_policy == FailurePolicy::ContinueWithRejected
        || plan.items.iter().all(|item| item.error.is_none()))
        && (plan.unresolved_policy == UnresolvedPolicy::PerFileNoMatch
            || plan.unresolved.is_empty())
}

struct FolderBatchMode {
    snapshot: Arc<FolderReview>,
    requested_output_root: String,
    excluded: Vec<FolderBatchExclusion>,
    kind: FolderBatchKind,
}

#[derive(Clone, Copy)]
pub(super) enum FolderBatchKind {
    Cleanup,
    Encode,
    Extract,
}

pub(super) struct Candidate {
    asset_id: String,
    name: String,
    output: String,
    needs_output: bool,
    extract: ExtractSelector,
}
pub(super) struct BatchUi {
    pub open: bool,
    pub candidates: Vec<Candidate>,
    pub(super) generation: u64,
    extract: bool,
    pub(super) failure: FailurePolicy,
    unresolved: UnresolvedPolicy,
    plan: Option<Arc<BatchPlanReview>>,
    folder: Option<FolderBatchMode>,
    packet_split: bool,
    active: Option<String>,
    result: Option<Arc<BatchResult>>,
    history: Vec<BatchSummary>,
    cursor: Option<String>,
    snapshot: Option<String>,
    pub(super) last_poll: Instant,
}
impl Default for BatchUi {
    fn default() -> Self {
        Self {
            open: false,
            candidates: Vec::new(),
            generation: 0,
            extract: false,
            failure: FailurePolicy::RejectAll,
            unresolved: UnresolvedPolicy::Reject,
            plan: None,
            folder: None,
            packet_split: false,
            active: None,
            result: None,
            history: Vec::new(),
            cursor: None,
            snapshot: None,
            last_poll: Instant::now(),
        }
    }
}
impl BatchUi {
    pub(super) fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        if self.folder.is_none() {
            self.plan = None;
        }
    }
    pub(super) fn is_folder_review(&self) -> bool {
        self.folder.is_some()
    }
    pub(super) fn contains(&self, id: &str) -> bool {
        self.candidates.iter().any(|item| item.asset_id == id)
    }
}
impl WizApp {
    pub(super) fn batch_select(&mut self, asset: &AssetSummary, included: bool) {
        if self.projects.active || self.pending.is_some() || self.batch.is_folder_review() {
            return;
        }
        if included {
            if self.batch.contains(&asset.id) {
                return;
            }
            if self.batch.candidates.len() >= nw_domain::batches::MAX_BATCH_ITEMS {
                self.error = Some("A batch contains at most 64 explicit candidates; no files were silently omitted.".into());
                return;
            }
            self.batch.candidates.push(Candidate {
                asset_id: asset.id.clone(),
                name: asset.display_name.clone(),
                output: String::new(),
                needs_output: true,
                extract: ExtractSelector {
                    kind: ExtractKind::Audio,
                    ordinal: 1,
                },
            });
        } else {
            self.batch
                .candidates
                .retain(|item| item.asset_id != asset.id);
        }
        self.batch.invalidate();
    }
    pub(super) fn schedule_batch(&mut self, ctx: &egui::Context) {
        if !self.cleanup_actions_allowed(ctx) || self.waiting || self.pending.is_some() {
            return;
        }
        if !self.batch.is_folder_review()
            && !self.batch.packet_split
            && let Some(index) = self
                .batch
                .candidates
                .iter()
                .position(|item| item.needs_output)
        {
            let item = &mut self.batch.candidates[index];
            item.needs_output = false;
            let id = item.asset_id.clone();
            self.query(
                "assets.output_suggest",
                json!({"id":id}),
                Action::BatchOutput(self.batch.generation, index),
                ctx,
            );
            return;
        }
        if self.batch.active.is_some()
            && self
                .batch
                .result
                .as_ref()
                .is_none_or(|result| !result.complete)
        {
            if self.batch.last_poll.elapsed() >= Duration::from_secs(1) {
                self.batch.last_poll = Instant::now();
                self.query(
                    "batches.inspect",
                    json!({"id":self.batch.active}),
                    Action::BatchInspect,
                    ctx,
                );
            }
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }
    pub(super) fn batch_history_expired(&mut self) {
        self.batch.history.clear();
        self.batch.cursor = None;
        self.batch.snapshot = None;
    }
    pub(super) fn run_reviewed_batch(&mut self, ctx: &egui::Context) {
        if self.cleanup_actions_allowed(ctx)
            && !self.folder.open
            && !self.waiting
            && self.pending.is_none()
            && let Some(plan) = self.batch.plan.clone().filter(|plan| plan_can_submit(plan))
        {
            self.mutate(
                "batches.submit",
                json!({"plan_id":plan.id,"plan_hash":plan.hash}),
                Action::BatchSubmit,
                ctx,
            );
        }
    }
    fn review_batch(&mut self, ctx: &egui::Context) {
        if !self.cleanup_actions_allowed(ctx) || self.folder.open || self.batch.is_folder_review() {
            return;
        }
        if self.batch.extract {
            let input = ExtractBatchInput {
                items: self
                    .batch
                    .candidates
                    .iter()
                    .map(|item| ExtractBatchItem {
                        target: ItemInput {
                            asset_id: item.asset_id.clone(),
                            output: item.output.clone(),
                        },
                        selector: item.extract,
                    })
                    .collect(),
                failure_policy: self.batch.failure,
            };
            match input.validate() {
                Ok(()) => self.query(
                    "streams.extract.batch_plan",
                    json!(input),
                    Action::BatchPlan(self.batch.generation),
                    ctx,
                ),
                Err(error) => self.error = Some(format!("{}: {}", error.code, error.message)),
            }
            return;
        }
        let input = self.normalized_intent().and_then(|intent| {
            let input = CleanBatchInput {
                overwrite: self.cleanup_collision,
                items: self
                    .batch
                    .candidates
                    .iter()
                    .map(|item| ItemInput {
                        asset_id: item.asset_id.clone(),
                        output: item.output.clone(),
                    })
                    .collect(),
                intent,
                file_times: self.file_times,
                execution_limits: self.execution_limits.clone(),
                failure_policy: self.batch.failure,
                unresolved_policy: self.batch.unresolved,
            };
            input
                .validate()
                .map_err(|error| format!("{}: {}", error.code, error.message))?;
            Ok(input)
        });
        match input {
            Ok(input) => self.query(
                "streams.clean.batch_plan",
                json!(input),
                Action::BatchPlan(self.batch.generation),
                ctx,
            ),
            Err(error) => self.error = Some(error),
        }
    }
    pub(super) fn review_folder_batch(
        &mut self,
        snapshot: &FolderReview,
        output_root: &str,
        output_layout: nw_domain::batches::FolderOutputLayout,
        copy_companions: bool,
        ctx: &egui::Context,
    ) {
        if !self.cleanup_actions_allowed(ctx) {
            return;
        }
        let input = self.normalized_intent().and_then(|intent| {
            let input = CleanFolderBatchInput {
                overwrite: self.cleanup_collision,
                snapshot_id: snapshot.id.clone(),
                snapshot_hash: snapshot.hash.clone(),
                output_root: output_root.into(),
                output_layout,
                copy_companions,
                intent,
                file_times: self.file_times,
                execution_limits: self.execution_limits.clone(),
                failure_policy: self.batch.failure,
                unresolved_policy: self.batch.unresolved,
            };
            input
                .validate()
                .map_err(|error| format!("{}: {}", error.code, error.message))?;
            Ok(input)
        });
        match input {
            Ok(input) => self.query(
                "streams.clean.folder_batch_plan",
                json!(input),
                Action::FolderBatchPlan(self.batch.generation),
                ctx,
            ),
            Err(error) => self.error = Some(error),
        }
    }
    pub(super) fn review_folder_encoding(
        &mut self,
        settings: nw_domain::avc_export::FolderEncodeInput,
        ctx: &egui::Context,
    ) {
        if self.cleanup_actions_allowed(ctx) {
            self.query(
                "media.encode_folder_plan",
                json!(settings),
                Action::FolderBatchPlan(self.batch.generation),
                ctx,
            );
        }
    }
    pub(super) fn open_folder_batch(
        &mut self,
        generation: u64,
        snapshot: Arc<FolderReview>,
        requested_output_root: String,
        review: FolderBatchReview,
        kind: FolderBatchKind,
    ) {
        if generation != self.batch.generation {
            self.status =
                "Cleanup controls changed while planning. Review the folder again.".into();
            return;
        }
        self.batch.packet_split = false;
        self.batch.folder = Some(FolderBatchMode {
            snapshot,
            requested_output_root,
            excluded: review.excluded,
            kind,
        });
        self.batch.plan = Some(Arc::new(review.plan));
        self.batch.open = true;
        self.close_folder();
        self.status =
            "Folder batch reviewed. Inspect the destinations and exclusions before running.".into();
    }

    pub(super) fn invalidate_packet_split(&mut self) {
        if self.batch.packet_split {
            self.batch.invalidate();
        }
    }

    pub(super) fn review_packet_split(
        &mut self,
        input: nw_domain::packet_cut::SplitInput,
        ctx: &egui::Context,
    ) {
        if self.cleanup_actions_allowed(ctx) && !self.folder.open {
            self.batch.folder = None;
            self.batch.invalidate();
            self.query(
                "media.split_plan",
                json!(input),
                Action::BatchPlan(self.batch.generation),
                ctx,
            );
        }
    }

    pub(super) fn batch_policy_controls(&mut self, ui: &mut egui::Ui, include_unresolved: bool) {
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label("Rejected candidates");
            changed |= ui
                .selectable_value(
                    &mut self.batch.failure,
                    FailurePolicy::RejectAll,
                    "Refuse the batch",
                )
                .changed();
            changed |= ui
                .selectable_value(
                    &mut self.batch.failure,
                    FailurePolicy::ContinueWithRejected,
                    "Keep rejected rows and run accepted files",
                )
                .changed();
        });
        if include_unresolved {
            if self.cleanup_collision_control(ui) {
                self.changed();
            }
            ui.horizontal(|ui| {
                ui.label("Indices absent from every eligible stream");
                changed |= ui
                    .selectable_value(
                        &mut self.batch.unresolved,
                        UnresolvedPolicy::Reject,
                        "Refuse submission",
                    )
                    .changed();
                changed |= ui
                    .selectable_value(
                        &mut self.batch.unresolved,
                        UnresolvedPolicy::PerFileNoMatch,
                        "Apply each file's explicit no-match policy",
                    )
                    .changed();
            });
        }
        if changed {
            self.batch.invalidate();
        }
    }
    pub(super) fn receive_batch(&mut self, action: Action, result: Value) -> Result<(), String> {
        match action {
            Action::BatchOutput(generation, index) => {
                if let Some(item) = self.batch.candidates.get_mut(index) {
                    if generation == self.batch.generation {
                        if item.output.is_empty() {
                            item.output = result["output"]
                                .as_str()
                                .ok_or("Batch output suggestion missing")?
                                .into();
                        }
                    } else if item.output.is_empty() {
                        item.needs_output = true;
                    }
                }
            }
            Action::BatchPlan(generation) => {
                let plan: BatchPlanReview =
                    serde_json::from_value(result).map_err(|error| error.to_string())?;
                if generation == self.batch.generation {
                    self.batch.packet_split =
                        plan.items.iter().any(|item| item.packet_cut.is_some());
                    self.batch.open |= self.batch.packet_split;
                    self.batch.plan = Some(Arc::new(plan));
                    self.status = "Batch reviewed. Inspect every candidate before running.".into();
                } else {
                    self.status =
                        "Batch controls changed. Review the current candidates again.".into();
                }
            }
            Action::BatchSubmit => {
                let id = result["batch_id"]
                    .as_str()
                    .filter(|id| !id.trim().is_empty())
                    .ok_or("Accepted batch identity missing")?
                    .to_owned();
                self.status = format!(
                    "Batch accepted: {id}. Closing this window leaves accepted jobs running."
                );
                self.batch.active = Some(id);
                self.batch.plan = None;
                self.batch.result = None;
                self.batch.last_poll = Instant::now() - Duration::from_secs(2);
                self.last_jobs = Instant::now() - Duration::from_secs(2);
            }
            Action::BatchInspect => {
                self.batch.result = Some(Arc::new(
                    serde_json::from_value(result).map_err(|error| error.to_string())?,
                ));
                self.batch.last_poll = Instant::now();
            }
            Action::BatchCancel => {
                self.status = "Batch cancellation requests recorded. Child states confirm when workers have stopped; publishing members may complete.".into();
                self.batch.last_poll = Instant::now() - Duration::from_secs(2);
            }
            Action::BatchHistory => {
                let page: SnapshotPage<BatchSummary> =
                    serde_json::from_value(result).map_err(|error| error.to_string())?;
                self.batch.history = page.items;
                self.batch.cursor = page.next_cursor;
                self.batch.snapshot = Some(page.snapshot_id);
            }
            _ => return Err("Unexpected batch response action".into()),
        }
        Ok(())
    }
}
