//! Media batch composition. Child media plans and jobs remain the authoritative engine work.
mod folder;
mod retained;

use super::*;
use folder::validate_folder_destination;
use nw_domain::batches::{
    Batch, BatchPlan, BatchPlanReview, BatchResult, CleanBatchInput, CleanFolderBatchInput,
    CleanupOutcome, ExtractBatchInput, ExtractFolderBatchInput, ExtractSelector, FailurePolicy,
    FolderBatchExclusion, FolderBatchReview, FolderIntakeFailures, FolderOutputLayout, ItemInput,
    ItemResult, PlanReference, PlannedItem, PlannedItemView, ReviewedExtraction, UnresolvedIndex,
    UnresolvedPolicy,
};
use nw_domain::ingest::{
    CompanionIntakePolicy, FOLDER_COMPANION_FORMAT, FolderCompanionSource, FolderEntry,
    FolderEntryOutcome, FolderSnapshot,
};
use std::collections::BTreeMap;

const FOLDER_BATCH_COMMAND: &str = "streams.clean.folder_batch_plan";

pub(super) struct MemberLease {
    index: u32,
    reference: PlanReference,
    source: files::SourceStamp,
    output_parent: files::DirectoryStamp,
}
pub(super) struct BatchPreflight {
    components: Vec<files::SourceStamp>,
    members: Vec<MemberLease>,
}
fn rejected(mut error: DomainError) -> DomainError {
    let mut end = error.message.len().min(2048);
    while !error.message.is_char_boundary(end) {
        end -= 1;
    }
    error.message.truncate(end);
    error
}

struct CompanionAsset {
    asset: Asset,
    source: FolderCompanionSource,
}

struct CleanupFolderContext<'a> {
    source: &'a files::DirectoryStamp,
    output: &'a files::DirectoryStamp,
    policy_revision: u64,
    companions: &'a BTreeMap<String, CompanionAsset>,
    intake_failures: Option<FolderIntakeFailures>,
}

struct ReviewedBatchItems {
    items: Vec<PlannedItem>,
    children: Vec<Plan>,
    folder_intake: Option<FolderIntakeFailures>,
}

impl Service {
    pub(super) fn batch_child_command(&self, context: &Context, command: &str) -> Result<()> {
        if self
            .policy(context)?
            .as_ref()
            .is_some_and(|policy| !policy.allows_command(command))
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                format!("Batch composition requires current {command} command access"),
            ));
        }
        Ok(())
    }
    pub(super) fn prepare_batch(
        &self,
        context: &Context,
        input: CleanBatchInput,
        now: u64,
        cancel: &CancellationToken,
    ) -> Result<BatchPlan> {
        self.prepare_cleanup_batch(context, input, now, cancel, None)
    }

    fn prepare_cleanup_batch(
        &self,
        context: &Context,
        input: CleanBatchInput,
        now: u64,
        cancel: &CancellationToken,
        folder: Option<CleanupFolderContext<'_>>,
    ) -> Result<BatchPlan> {
        input.validate()?;
        let (command, revision) = match &folder {
            Some(folder) => (FOLDER_BATCH_COMMAND, folder.policy_revision),
            None => (
                "streams.clean.batch_plan",
                self.policy(context)?
                    .as_ref()
                    .map_or(0, |policy| policy.revision),
            ),
        };
        let companions = folder.as_ref().map(|folder| folder.companions);
        self.batch_child_command(context, "streams.clean")?;
        self.admit_execution_limits(context, &input.execution_limits)?;
        let mut unresolved = BTreeSet::new();
        let mut source_objects = Vec::new();
        for (kind, selector) in [
            (0, &input.intent.audio_selection.selector),
            (1, &input.intent.subtitle_selection.selector),
        ] {
            if let nw_domain::mux::Selector::SourceIndices { values } = selector {
                for index in values {
                    unresolved.insert((kind, *index));
                }
            }
        }
        // Authorize every source before retaining a preview; an invisible source never becomes a row.
        for item in &input.items {
            if cancel.is_cancelled() {
                return Err(DomainError::new("CANCELLED", "Batch preview cancelled"));
            }
            if let Some(companion) = companions.and_then(|files| files.get(&item.asset_id)) {
                if let Some(object) = &companion.asset.source_object {
                    source_objects.push(object.clone());
                }
                continue;
            }
            let asset: Asset = self
                .store
                .get(&named("asset", &item.asset_id)?)?
                .ok_or_else(DomainError::object_not_found)?;
            self.object(context, &asset.id, &asset.creator)?;
            if let Some(object) = &asset.source_object {
                source_objects.push(object.clone());
            }
            for stream in &asset.probe.streams {
                let kind = match stream.kind {
                    nw_domain::mux::StreamKind::Audio => Some(0),
                    nw_domain::mux::StreamKind::Subtitle => Some(1),
                    _ => None,
                };
                if let Some(kind) = kind {
                    unresolved.remove(&(kind, stream.index));
                }
            }
        }
        let mut replacement_targets = Vec::new();
        let mut items = self.review_batch_items(
            context,
            input.items.iter().map(|item| (item, None)),
            cancel,
            companions,
            |item, _, _| {
                let plan = if let Some(companion) =
                    companions.and_then(|files| files.get(&item.asset_id))
                {
                    self.prepare_cleanup_copy(
                        context,
                        companion.asset.clone(),
                        (&item.output, input.overwrite),
                        input.execution_limits.clone(),
                        cancel,
                        |engine, asset, output, replacement| {
                            engine.companion_copy_plan_at(
                                asset,
                                (output, replacement),
                                input.file_times,
                                &context.principal,
                                now,
                                companion.source.clone(),
                            )
                        },
                    )?
                } else {
                    self.prepare_cleanup(context, input.clean_input(item), now, cancel)?
                };
                if let Some(folder) = &folder {
                    validate_folder_destination(folder.output, item, &plan)?;
                }
                let rights = nw_domain::plans::validate_requirements(&plan)?;
                if let Some(target) = &rights.output_create.reviewed_replacement {
                    if source_objects.contains(&target.object) {
                        return Err(DomainError::new(
                            "SOURCE_OUTPUT_ALIAS",
                            "A replacement target is an input to this batch",
                        ));
                    }
                    if replacement_targets.contains(&target.object) {
                        return Err(DomainError::new(
                            "OUTPUT_COLLISION",
                            "Two candidates replace the same native output object",
                        ));
                    }
                    replacement_targets.push(target.object.clone());
                }
                Ok(plan)
            },
        )?;
        if let Some(folder) = folder {
            folder.source.revalidate()?;
            folder.output.revalidate()?;
            self.root_authority(context, folder.source.path(), false)?;
            self.root_authority(context, folder.output.path(), true)?;
            items.folder_intake = folder.intake_failures;
        }
        let retention = if input.overwrite.is_no_replace() {
            None
        } else {
            Some(self.mutation.lock().map_err(|_| lock_error())?)
        };
        if cancel.is_cancelled() {
            return Err(DomainError::new("CANCELLED", "Batch review cancelled"));
        }
        self.confirm_batch_policy(context, revision, command)?;
        if retention.is_some() {
            for child in &items.children {
                self.plan_source_path(context, child)?;
                self.plan_output_path(context, child)?;
                if child.required_rights.as_ref().is_some_and(|rights| {
                    matches!(
                        &rights.source_read.purpose,
                        nw_domain::plans::SourcePurpose::RetainedFolderCompanion { .. }
                    )
                }) {
                    continue;
                }
                self.object(context, &child.source.id, &child.source.creator)?;
            }
        }
        self.retain_batch_plan(
            context,
            now,
            input.failure_policy,
            input.unresolved_policy,
            unresolved
                .into_iter()
                .map(|(kind, source_index)| UnresolvedIndex {
                    kind: if kind == 0 {
                        nw_domain::mux::StreamKind::Audio
                    } else {
                        nw_domain::mux::StreamKind::Subtitle
                    },
                    source_index,
                })
                .collect(),
            items,
        )
    }

    pub(super) fn prepare_extract_batch(
        &self,
        context: &Context,
        input: ExtractBatchInput,
        now: u64,
        cancel: &CancellationToken,
    ) -> Result<BatchPlan> {
        input.validate()?;
        let revision = self
            .policy(context)?
            .as_ref()
            .map_or(0, |policy| policy.revision);
        self.batch_child_command(context, "streams.extract")?;
        let items = self.review_batch_items(
            context,
            input
                .items
                .iter()
                .map(|item| (&item.target, Some(item.selector))),
            cancel,
            None,
            |item, selector, _| self.prepare_extraction(context, item, selector, now),
        )?;
        self.confirm_batch_policy(context, revision, "streams.extract.batch_plan")?;
        self.retain_batch_plan(
            context,
            now,
            input.failure_policy,
            UnresolvedPolicy::PerFileNoMatch,
            Vec::new(),
            items,
        )
    }

    fn prepare_extraction(
        &self,
        context: &Context,
        item: &ItemInput,
        selector: Option<ExtractSelector>,
        now: u64,
    ) -> Result<Plan> {
        let selector = selector.ok_or_else(|| {
            DomainError::new("INVALID_PLAN", "Batch extraction has no track selector")
        })?;
        self.prepare_native_copy(
            context,
            &item.asset_id,
            &item.output,
            Default::default(),
            |engine, asset, output| {
                let index = selector.resolve(&asset.probe.streams)?;
                engine.extract_plan_at(asset, output, index, &context.principal, now)
            },
        )
    }

    pub(super) fn prepare_packet_split(
        &self,
        context: &Context,
        input: nw_domain::packet_cut::SplitInput,
        cancel: &CancellationToken,
        runtime: &tokio::runtime::Handle,
    ) -> Result<BatchPlanReview> {
        let input = input.resolve()?;
        self.batch_child_command(context, "media.cut")?;
        let initial_revision = self
            .policy(context)?
            .as_ref()
            .map_or(0, |policy| policy.revision);
        let source: Asset = self
            .store
            .get(&named("asset", &input.asset_id)?)?
            .ok_or_else(DomainError::object_not_found)?;
        self.object(context, &source.id, &source.creator)?;
        self.path(context, Path::new(&source.identity.path), false)?;
        let _permit = self
            .batch_preflights
            .clone()
            .try_acquire_owned()
            .map_err(|_| {
                DomainError::new("RESOURCE_LIMIT", "Packet split review capacity is full")
            })?;
        let ranges: Vec<_> = input.outputs.iter().map(|item| item.range).collect();
        let (stamp, results) = runtime.block_on(
            self.with_dispatch_launch_admission(self.engine()?.inspect_packet_cuts(
                &source,
                &ranges,
                cancel.clone(),
            )),
        )?;
        let _delivery = self.mutation.lock().map_err(|_| lock_error())?;
        self.confirm_batch_policy(context, initial_revision, "media.split_plan")?;
        self.batch_child_command(context, "media.cut")?;
        stamp.revalidate()?;
        let now = self.clock.now()?;
        let targets: Vec<_> = input
            .outputs
            .into_iter()
            .map(|item| ItemInput {
                asset_id: source.id.clone(),
                output: item.output,
            })
            .collect();
        let mut reviewed = self.review_batch_items(
            context,
            targets.iter().map(|item| (item, None)),
            cancel,
            None,
            |item, _, index| {
                results[index].clone()?;
                self.prepare_native_copy(
                    context,
                    &item.asset_id,
                    &item.output,
                    Default::default(),
                    |engine, current, output| {
                        if current.identity != source.identity
                            || current.source_object != source.source_object
                        {
                            return Err(DomainError::new(
                                "SOURCE_CHANGED",
                                "Registered split source changed during inspection",
                            ));
                        }
                        engine.packet_cut_plan_at(
                            current,
                            output,
                            ranges[index],
                            &context.principal,
                            now,
                        )
                    },
                )
            },
        )?;
        for (item, range) in reviewed.items.iter_mut().zip(ranges) {
            item.packet_cut = Some(range);
        }
        stamp.revalidate()?;
        let batch = self.retain_batch_plan(
            context,
            now,
            FailurePolicy::RejectAll,
            UnresolvedPolicy::Reject,
            Vec::new(),
            reviewed,
        )?;
        self.batch_review(context, &batch)
    }

    fn review_batch_items<'a>(
        &self,
        context: &Context,
        targets: impl ExactSizeIterator<Item = (&'a ItemInput, Option<ExtractSelector>)>,
        cancel: &CancellationToken,
        companions: Option<&BTreeMap<String, CompanionAsset>>,
        mut compile: impl FnMut(&ItemInput, Option<ExtractSelector>, usize) -> Result<Plan>,
    ) -> Result<ReviewedBatchItems> {
        let mut items = Vec::with_capacity(targets.len());
        let mut children = Vec::with_capacity(targets.len());
        let mut resolved_outputs = BTreeSet::new();
        for (index, (item, selector)) in targets.enumerate() {
            if cancel.is_cancelled() {
                return Err(DomainError::new("CANCELLED", "Batch preview cancelled"));
            }
            let companion = companions.and_then(|files| files.get(&item.asset_id));
            let asset: Asset = if let Some(companion) = companion {
                companion.asset.clone()
            } else {
                self.store
                    .get(&named("asset", &item.asset_id)?)?
                    .ok_or_else(DomainError::object_not_found)?
            };
            self.object(context, &asset.id, &asset.creator)?;
            let mut candidate = PlannedItem {
                index: index as u32,
                asset_id: asset.id.clone(),
                source_sha256: asset.identity.sha256.clone(),
                source_bytes: asset.identity.bytes.clone(),
                output_name: item
                    .output
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or("")
                    .to_owned(),
                requested_output: item.output.clone(),
                plan: None,
                action: None,
                error: None,
                companion: companion.map(|companion| companion.source.clone()),
                packet_cut: None,
                extraction: selector.map(|selector| ReviewedExtraction {
                    selector,
                    source_index: None,
                }),
            };
            match compile(item, selector, index) {
                Ok(plan) => {
                    if !resolved_outputs.insert(plan.output.clone()) {
                        candidate.error = Some(DomainError::new(
                            "OUTPUT_COLLISION",
                            "Two reviewed candidates select the same canonical output",
                        ));
                    } else {
                        candidate.output_name = plan
                            .output
                            .rsplit(['/', '\\'])
                            .next()
                            .unwrap_or("")
                            .to_owned();
                        candidate.requested_output = plan.output.clone();
                        candidate.action = Some(plan.resolution.action.clone());
                        if let Some(extraction) = &mut candidate.extraction {
                            extraction.source_index = plan
                                .resolution
                                .outcomes
                                .iter()
                                .find(|outcome| outcome.output_index == Some(0))
                                .map(|outcome| outcome.source_index);
                        }
                        candidate.plan = Some(PlanReference {
                            id: plan.id.clone(),
                            hash: plan.hash.clone(),
                        });
                        children.push(plan);
                    }
                }
                Err(error) => candidate.error = Some(rejected(error)),
            }
            items.push(candidate);
        }
        Ok(ReviewedBatchItems {
            items,
            children,
            folder_intake: None,
        })
    }

    fn confirm_batch_policy(&self, context: &Context, revision: u64, command: &str) -> Result<()> {
        let current = self.policy(context)?;
        if current.as_ref().map_or(0, |policy| policy.revision) != revision
            || current
                .as_ref()
                .is_some_and(|policy| !policy.allows_command(command))
        {
            return Err(DomainError::new(
                "STALE_REVISION",
                "Access policy changed while preparing the media batch",
            ));
        }
        Ok(())
    }

    fn retain_batch_plan(
        &self,
        context: &Context,
        now: u64,
        failure_policy: FailurePolicy,
        unresolved_policy: UnresolvedPolicy,
        unresolved: Vec<UnresolvedIndex>,
        reviewed: ReviewedBatchItems,
    ) -> Result<BatchPlan> {
        let mut plan = BatchPlan {
            schema_version: 1,
            id: Uuid::new_v4().to_string(),
            creator: context.principal.clone(),
            data_root: self.store.root_id().into(),
            hash: String::new(),
            created_at: now.to_string(),
            expires_at: now
                .checked_add(1800)
                .ok_or_else(|| DomainError::new("RESOURCE_LIMIT", "Batch plan clock exhausted"))?
                .to_string(),
            failure_policy,
            unresolved_policy,
            unresolved,
            items: reviewed.items,
            folder_intake: reviewed.folder_intake,
        };
        plan.hash = plan.digest()?;
        self.store
            .retain_media_batch_review(&plan, &reviewed.children)?;
        Ok(plan)
    }
}
