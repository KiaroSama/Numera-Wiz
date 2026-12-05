//! Commit accepted batches and cancellation receipts in owned transactions.
use super::*;

impl Store {
    /// Stream child plans through one atomic receipt transaction; retain one full plan at a time.
    pub fn accept_batch_with_clock(
        &self,
        principal: &str,
        request: &Request,
        plan: &nw_domain::batches::BatchPlan,
        batch: &nw_domain::batches::Batch,
        authorization: &ExecutionAuthorization,
        clock: impl FnOnce() -> Result<u64>,
    ) -> Result<Response> {
        use nw_domain::batches::SubmitBatchInput;
        if request.command.id != "batches.submit" {
            return Err(DomainError::new(
                "INVALID_ACCEPTANCE",
                "This primitive accepts cleanup batches only",
            ));
        }
        self.commit_composed_with_clock(principal, request, clock, |table, now| {
            if batch.creator != principal
                || authorization.principal != principal
                || plan.data_root != self.root_id()
            {
                return Err(DomainError::new(
                    "INVALID_ACCEPTANCE",
                    "Batch acceptance principal/root differs",
                ));
            }
            plan.admits_submission()?;
            batch.validate(plan)?;
            let input: SubmitBatchInput = nw_domain::commands::parse(request.params.clone())?;
            if input.plan_id != plan.id
                || input.plan_hash != plan.hash
                || plan.expires_at.parse::<u64>().unwrap_or(0) <= now
            {
                return Err(DomainError::new(
                    "INVALID_ACCEPTANCE",
                    "Batch acceptance must match the current reviewed plan",
                ));
            }
            let batch_key = format!("batch/{}", batch.id);
            if table.get(batch_key.as_str()).map_err(storage)?.is_some() {
                return Err(DomainError::new(
                    "OBJECT_CONFLICT",
                    "Batch identity already exists",
                ));
            }
            let accepted_jobs = batch.members.iter().filter(|member| member.job_id.is_some()).count();
            if accepted_jobs > 0 {
                crate::media_execution::reserve_queue_room(table, accepted_jobs, 0)?;
            }
            let mut accepted = batch.clone();
            accepted.accepted_at = now.to_string();
            record_quota(table, &batch_key)?;
            table
                .insert(batch_key.as_str(), encode(&accepted)?.as_slice())
                .map_err(storage)?;
            let auth_bytes = encode(authorization)?;
            for (member, item) in accepted.members.iter().zip(&plan.items) {
                let Some(id) = &member.job_id else { continue };
                let reference = item.plan.as_ref().ok_or_else(|| {
                    DomainError::new(
                        "INVALID_ACCEPTANCE",
                        "Rejected candidate cannot start a job",
                    )
                })?;
                let child: nw_domain::records::Plan = {
                    let value = table
                        .get(format!("plan/{}", reference.id).as_str())
                        .map_err(storage)?
                        .ok_or_else(|| {
                            DomainError::new("INVALID_PLAN", "Batch child plan is missing")
                        })?;
                    nw_domain::plans::decode(decode(value.value())?)?
                };
                let rights = nw_domain::plans::validate_requirements(&child)?;
                let child_companion = match &rights.source_read.purpose {
                    nw_domain::plans::SourcePurpose::RetainedFolderCompanion { source } => {
                        Some(source)
                    }
                    _ => None,
                };
                if child.hash != reference.hash
                    || child_companion != item.companion.as_ref()
                    || child.source.id != item.asset_id
                    || child.source.identity.bytes != item.source_bytes
                    || child.source.identity.sha256 != item.source_sha256
                    || Some(&child.resolution.action) != item.action.as_ref()
                    || child.output != item.requested_output
                    || child.output.rsplit(['/', '\\']).next() != Some(item.output_name.as_str())
                    || child.expires_at.parse::<u64>().unwrap_or(0) <= now
                    || rights.data_root != self.root_id()
                {
                    return Err(DomainError::new(
                        "INVALID_ACCEPTANCE",
                        "Child plan differs from its frozen batch outcome",
                    ));
                }
                let key = format!("job/{id}");
                let auth_key = format!("job-auth/{id}");
                if table.get(key.as_str()).map_err(storage)?.is_some()
                    || table.get(auth_key.as_str()).map_err(storage)?.is_some()
                {
                    return Err(DomainError::new(
                        "OBJECT_CONFLICT",
                        "New batch job identity already exists",
                    ));
                }
                let job = Job {
                    native_nvidia_closure: None,
                    remux_progress: None,
                    progress: None,
                    file_times: None,
                    id: id.clone(),
                    creator: principal.into(),
                    plan: child,
                    state: JobState::Queued,
                    prepared_argv: None,
                    prepared_stages: Vec::new(),
                    owned_staging: None,
                    artifact: None,
                    verification: None,
                    error: None,
                };
                record_quota(table, &key)?;
                table
                    .insert(key.as_str(), encode(&job)?.as_slice())
                    .map_err(storage)?;
                record_quota(table, &auth_key)?;
                table
                    .insert(auth_key.as_str(), auth_bytes.as_slice())
                    .map_err(storage)?;
                legacy_reservation::reserve(table, self.root_id(), &job)?;
                legacy_cancel::reserve(table, self.root_id(), &job)?;
            }
            legacy_reservation::preserve_earlier_headroom(table, self.root_id())?;
            Ok(serde_json::json!({
                "batch_id":accepted.id,"plan_id":accepted.plan_id,"plan_hash":accepted.plan_hash,
                "members":accepted.members,"accepted_jobs":accepted_jobs,"accepted_at":accepted.accepted_at,
                "rejected_candidates":plan.items.iter().filter(|item| item.error.is_some()).count(),
            }))
        })
    }
    /// Cancellation patches and their scoped receipt commit together before tokens are signalled.
    pub fn cancel_batch_with_clock(
        &self,
        principal: &str,
        request: &Request,
        batch: &nw_domain::batches::Batch,
        patches: &[nw_domain::batches::CancelMember],
        result: Value,
        clock: impl FnOnce() -> Result<u64>,
    ) -> Result<Response> {
        if request.command.id != "batches.cancel"
            || patches.len() > nw_domain::batches::MAX_BATCH_ITEMS
        {
            return Err(DomainError::new(
                "INVALID_ACCEPTANCE",
                "Invalid bounded batch cancellation",
            ));
        }
        self.commit_with_receipt_context(principal, request, clock, |table, _now, receipt| {
            let input: nw_domain::commands::IdInput =
                nw_domain::commands::parse(request.params.clone())?;
            let stored: nw_domain::batches::Batch = {
                let value = table
                    .get(format!("batch/{}", input.id).as_str())
                    .map_err(storage)?
                    .ok_or_else(DomainError::object_not_found)?;
                decode(value.value())?
            };
            if input.id != batch.id
                || stored.id != batch.id
                || stored.plan_id != batch.plan_id
                || stored.plan_hash != batch.plan_hash
                || stored.members.len() != batch.members.len()
                || !stored
                    .members
                    .iter()
                    .zip(&batch.members)
                    .all(|(a, b)| a.index == b.index && a.job_id == b.job_id)
            {
                return Err(DomainError::new(
                    "INVALID_BATCH",
                    "Batch changed before cancellation",
                ));
            }
            let mut seen = std::collections::BTreeSet::new();
            for patch in patches {
                if !seen.insert(&patch.job_id)
                    || !stored
                        .members
                        .iter()
                        .any(|member| member.job_id.as_deref() == Some(patch.job_id.as_str()))
                {
                    return Err(DomainError::new(
                        "INVALID_BATCH",
                        "Cancellation contains an unknown/duplicate child",
                    ));
                }
                let key = format!("job/{}", patch.job_id);
                let mut job: Job = {
                    let value = table
                        .get(key.as_str())
                        .map_err(storage)?
                        .ok_or_else(DomainError::object_not_found)?;
                    decode_job(value.value())?
                };
                if job.id != patch.job_id || job.creator != stored.creator {
                    return Err(DomainError::new(
                        "INVALID_RECORD",
                        "Batch cancellation job identity differs",
                    ));
                }
                if job.state != patch.expected_state
                    || !matches!(
                        job.state,
                        JobState::Queued | JobState::Running | JobState::Verifying
                    )
                {
                    return Err(DomainError::new(
                        "STALE_JOB_STATE",
                        "A child passed its cancellable boundary",
                    ));
                }
                legacy_cancel::accept(
                    table,
                    self.root_id(),
                    &job,
                    receipt,
                    Some(&stored.id),
                    &result,
                )?;
                if job.state == JobState::Queued {
                    job.state = JobState::Cancelled;
                    legacy_reservation::retire(table, self.root_id(), &job)?;
                    table
                        .insert(key.as_str(), encode(&job)?.as_slice())
                        .map_err(storage)?;
                }
            }
            Ok(result)
        })
    }
}
