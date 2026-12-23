//! Durable legacy acceptance through the shared job, reservation and receipt transaction.
use super::*;
use nw_domain::commands::SubmitInput;
use tokio_util::sync::CancellationToken;

fn require_retained_review(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    root: &str,
    plan: &Plan,
) -> Result<()> {
    let key = format!("plan/{}", plan.id);
    let row = table.get(key.as_str()).map_err(storage)?.ok_or_else(|| {
        DomainError::new(
            "INVALID_PLAN",
            "Reviewed plan disappeared before durable acceptance",
        )
    })?;
    let retained = nw_domain::plans::decode(decode(row.value())?)?;
    if !retained
        .required_rights
        .as_ref()
        .is_some_and(|rights| rights.data_root == root)
        || encode(&retained)? != encode(plan)?
    {
        return Err(DomainError::new(
            "INVALID_PLAN",
            "Retained plan or data root changed before durable acceptance",
        ));
    }
    Ok(())
}

impl Store {
    /// Accept a reviewed legacy job and its execution authorization against the transaction clock.
    pub fn accept_legacy_job_with_clock(
        &self,
        request: &Request,
        job: &Job,
        authorization: &ExecutionAuthorization,
        cancellation: &CancellationToken,
        clock: impl FnOnce() -> Result<u64>,
    ) -> Result<Response> {
        self.accept_legacy_job(request, job, authorization, cancellation, clock, false)
    }

    /// Accept a service submission only with its exact retained review in this transaction.
    pub fn accept_retained_legacy_job_with_clock(
        &self,
        request: &Request,
        job: &Job,
        authorization: &ExecutionAuthorization,
        cancellation: &CancellationToken,
        clock: impl FnOnce() -> Result<u64>,
    ) -> Result<Response> {
        self.accept_legacy_job(request, job, authorization, cancellation, clock, true)
    }

    fn accept_legacy_job(
        &self,
        request: &Request,
        job: &Job,
        authorization: &ExecutionAuthorization,
        cancellation: &CancellationToken,
        clock: impl FnOnce() -> Result<u64>,
        require_retained_plan: bool,
    ) -> Result<Response> {
        if request.command.id != "jobs.submit" {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "This acceptance primitive owns jobs.submit only",
            ));
        }
        let principal = &authorization.principal;
        self.commit_composed_with_clock(principal, request, clock, |table, now| {
            if cancellation.is_cancelled() {
                return Err(DomainError::new(
                    "CANCELLED",
                    "Request cancelled before fresh acceptance",
                ));
            }
            if job.plan.expires_at.parse::<u64>().unwrap_or(0) <= now {
                return Err(DomainError::new(
                    "INVALID_PLAN",
                    "Reviewed plan expired before durable acceptance",
                ));
            }
            let input: SubmitInput = nw_domain::commands::parse(request.params.clone())?;
            if job.creator != *principal
                || job.state != JobState::Queued
                || job.plan.id != input.plan_id
                || job.plan.hash != input.plan_hash
                || job.id.is_empty()
                || job.id.len() > 128
                || !job
                    .id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
            {
                return Err(DomainError::new(
                    "INVALID_ACCEPTANCE",
                    "New job must match the accepting principal and frozen queued plan",
                ));
            }
            if require_retained_plan {
                require_retained_review(table, self.root_id(), &job.plan)?;
            }
            crate::media_execution::reserve_queue_room(table, 1, 0)?;
            for (record_key, bytes) in [
                (format!("job/{}", job.id), encode(job)?),
                (format!("job-auth/{}", job.id), encode(authorization)?),
            ] {
                if table.get(record_key.as_str()).map_err(storage)?.is_some() {
                    return Err(DomainError::new(
                        "OBJECT_CONFLICT",
                        "Job identity already exists",
                    ));
                }
                record_quota(table, &record_key)?;
                table
                    .insert(record_key.as_str(), bytes.as_slice())
                    .map_err(storage)?;
            }
            legacy_reservation::reserve(table, self.root_id(), job)?;
            legacy_cancel::reserve(table, self.root_id(), job)?;
            legacy_reservation::preserve_earlier_headroom(table, self.root_id())?;
            Ok(serde_json::json!({"job_id":job.id,"state":"queued"}))
        })
    }
}
