//! Bounded records, replay-first acceptance and atomic execution journals.
mod batch_records;

use super::*;
use nw_domain::{
    access::{AccessProfile, ExecutionAuthorization, ObjectAction, ObjectKind, Publication},
    records::{FileIdentity, JobState, Plan},
};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

fn valid_key(key: &str) -> Result<()> {
    if key.len() > 512 || key.is_empty() || key.starts_with("meta/") || key.starts_with("receipt/")
    {
        return Err(DomainError::new(
            "INVALID_RECORD",
            "Invalid internal record key",
        ));
    }
    Ok(())
}
pub(crate) fn record_quota(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    key: &str,
) -> Result<()> {
    if table.get(key).map_err(storage)?.is_some() {
        return Ok(());
    }
    if table.len().map_err(storage)? >= 49000 {
        return Err(DomainError::new(
            "RESOURCE_LIMIT",
            "Generation record headroom exhausted",
        ));
    }
    let namespace = key.split('/').next().unwrap_or("");
    let prefix = format!("{namespace}/");
    let exists = table
        .range(prefix.as_str()..)
        .map_err(storage)?
        .next()
        .transpose()
        .map_err(storage)?
        .is_some_and(|(name, _)| name.value().starts_with(&prefix));
    if !exists && table.get(namespace).map_err(storage)?.is_none() {
        let mut namespaces = std::collections::BTreeSet::new();
        for row in table.iter().map_err(storage)? {
            let (name, _) = row.map_err(storage)?;
            namespaces.insert(name.value().split('/').next().unwrap_or("").to_owned());
            if namespaces.len() >= 128 {
                return Err(DomainError::new(
                    "RESOURCE_LIMIT",
                    "Generation namespace headroom exhausted",
                ));
            }
        }
    }
    for (prefix, limit) in [
        ("asset/", 4096usize),
        ("batch-plan/", 128),
        ("batch/", 1024),
        ("generation-migration/", 16),
        ("generation-promotion/", 16),
        ("generation-initialization/", 16),
        ("generation-restoration/", 16),
        ("generation-media-v2/", 16),
        ("restoration-control/", 16),
        ("job/", 4096),
        ("job-payload/", 4096),
        ("job-queue/", 128),
        ("job-auth/", 4096),
        ("job-auth-v2/", 4096),
        ("job-input-v2/", 4096),
        ("publication/", 4096),
        ("profile/", 128),
        ("plan/", 512),
        ("receipt/", 10000),
    ] {
        if key.starts_with(prefix) {
            let mut count = 0;
            for row in table.range(prefix..).map_err(storage)? {
                let (name, _) = row.map_err(storage)?;
                if !name.value().starts_with(prefix) {
                    break;
                }
                count += 1;
                if count >= limit {
                    return Err(DomainError::new(
                        "RESOURCE_LIMIT",
                        format!(
                            "Retained {prefix} record quota reached; protected history was not evicted"
                        ),
                    ));
                }
            }
            break;
        }
    }
    Ok(())
}
fn execution_policy(
    profile: &AccessProfile,
    authorization: &ExecutionAuthorization,
    job: &Job,
) -> Result<()> {
    use std::path::Path;
    let source = &job.plan.source;
    if job.plan.schema_version == 2 {
        let rights = nw_domain::plans::validate_requirements(&job.plan)?;
        if let nw_domain::plans::SourcePurpose::CreatorBoundManaged { principal } =
            &rights.source_read.purpose
            && (principal != &authorization.principal || !profile.owned_object_access)
        {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Creator-bound execution authority was withdrawn",
            ));
        }
    }
    if !profile.enabled
        || profile.principal != authorization.principal
        || !profile.allows_command("jobs.submit")
        || !profile.allows_object(
            ObjectKind::Plan,
            &job.plan.id,
            &job.plan.creator,
            ObjectAction::Submit,
        )
        || !profile
            .read_roots
            .iter()
            .any(|root| Path::new(&source.identity.path).starts_with(root))
        || !profile
            .write_roots
            .iter()
            .any(|root| Path::new(&job.plan.output).starts_with(root))
    {
        return Err(DomainError::new(
            "PERMISSION_DENIED",
            "Current execution command, object or path authority was revoked",
        ));
    }
    Ok(())
}
pub(super) fn decode_job(bytes: &[u8]) -> Result<Job> {
    let raw: Value = decode(bytes)?;
    nw_domain::plans::decode(
        raw.get("plan")
            .cloned()
            .ok_or_else(|| DomainError::new("INVALID_PLAN", "Stored job has no plan"))?,
    )?;
    serde_json::from_value(raw).map_err(storage)
}
impl Store {
    pub fn registered_asset_record(
        &self,
        key: &str,
    ) -> Result<Option<(nw_domain::records::Asset, String)>> {
        valid_key(key)?;
        let asset_id = key
            .strip_prefix("asset/")
            .ok_or_else(|| DomainError::new("VALIDATION_ERROR", "Registered asset key required"))?;
        let read = self.db.begin_read().map_err(storage)?;
        let table = read.open_table(RECORDS).map_err(storage)?;
        let entry = table.get(key).map_err(storage)?;
        let Some(entry) = entry else { return Ok(None) };
        let bytes = entry.value();
        let asset: nw_domain::records::Asset = decode(bytes)?;
        if asset.id != asset_id {
            return Err(DomainError::new(
                "STORAGE_ERROR",
                "Registered asset identity differs from its key",
            ));
        }
        Ok(Some((asset, nw_domain::projects::hash(bytes))))
    }

    pub fn get_plan(&self, id: &str) -> Result<Option<nw_domain::records::Plan>> {
        if id.is_empty()
            || id.len() > 128
            || !id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
        {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "Invalid bounded plan identifier",
            ));
        }
        let raw: Option<Value> = self.get(&format!("plan/{id}"))?;
        raw.map(nw_domain::plans::decode).transpose()
    }
    /// Visit one immutable read transaction without retaining full records in a collection.
    pub fn visit<T: DeserializeOwned>(
        &self,
        prefix: &str,
        mut visitor: impl FnMut(T) -> Result<()>,
    ) -> Result<()> {
        valid_key(prefix)?;
        let read = self.db.begin_read().map_err(storage)?;
        let table = read.open_table(RECORDS).map_err(storage)?;
        for row in table.range(prefix..).map_err(storage)? {
            let (key, value) = row.map_err(storage)?;
            if !key.value().starts_with(prefix) {
                break;
            }
            visitor(decode(value.value())?)?;
        }
        Ok(())
    }
    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        valid_key(key)?;
        let read = self.db.begin_read().map_err(storage)?;
        let table = read.open_table(RECORDS).map_err(storage)?;
        table
            .get(key)
            .map_err(storage)?
            .map(|value| decode(value.value()))
            .transpose()
    }
    pub fn list<T: DeserializeOwned>(&self, prefix: &str, limit: usize) -> Result<Vec<T>> {
        self.rows(prefix, limit)
            .map(|rows| rows.into_iter().map(|(_, value)| value).collect())
    }
    pub fn rows<T: DeserializeOwned>(
        &self,
        prefix: &str,
        limit: usize,
    ) -> Result<Vec<(String, T)>> {
        valid_key(prefix)?;
        if limit == 0 || limit > 10000 {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Record page limit exceeds 10000",
            ));
        }
        let read = self.db.begin_read().map_err(storage)?;
        let table = read.open_table(RECORDS).map_err(storage)?;
        let mut records = Vec::new();
        for row in table.range(prefix..).map_err(storage)? {
            let (key, value) = row.map_err(storage)?;
            if !key.value().starts_with(prefix) {
                break;
            }
            if records.len() == limit {
                return Err(DomainError::new(
                    "RESOURCE_LIMIT",
                    "Result exceeds the admitted page; narrow the query",
                ));
            }
            records.push((key.value().to_owned(), decode(value.value())?));
        }
        Ok(records)
    }
    pub fn remove(&self, key: &str) -> Result<()> {
        valid_key(key)?;
        let write = if key.starts_with("credential/") {
            self.db.begin_control_write()
        } else {
            self.db.begin_write()
        }
        .map_err(storage)?;
        {
            let mut table = write.open_table(RECORDS).map_err(storage)?;
            table.remove(key).map_err(storage)?;
        }
        write.commit().map_err(storage)
    }
    pub fn put(&self, key: &str, value: &impl Serialize) -> Result<()> {
        self.internal_batch(&[(key.into(), serde_json::to_value(value).map_err(storage)?)])
    }
    pub fn internal_batch(&self, records: &[(String, Value)]) -> Result<()> {
        self.write_internal_batch(records, 64)
    }
    pub fn retain_media_batch_review(
        &self,
        batch: &nw_domain::batches::BatchPlan,
        children: &[Plan],
    ) -> Result<()> {
        use nw_domain::batches::MAX_BATCH_ITEMS;
        batch.validate_hash()?;
        if batch.data_root != self.root_id()
            || children.len() > MAX_BATCH_ITEMS
            || !batch
                .items
                .iter()
                .filter_map(|item| {
                    item.plan.as_ref().map(|reference| {
                        (
                            reference.id.as_str(),
                            reference.hash.as_str(),
                            item.packet_cut,
                        )
                    })
                })
                .eq(children
                    .iter()
                    .map(|plan| (plan.id.as_str(), plan.hash.as_str(), plan.packet_cut)))
        {
            return Err(DomainError::new(
                "INVALID_PLAN",
                "Batch review does not match its child plans",
            ));
        }
        let mut records = Vec::with_capacity(children.len() + 1);
        for child in children {
            records.push((
                format!("plan/{}", child.id),
                serde_json::to_value(child).map_err(storage)?,
            ));
        }
        records.push((
            format!("batch-plan/{}", batch.id),
            serde_json::to_value(batch).map_err(storage)?,
        ));
        self.write_internal_batch(&records, MAX_BATCH_ITEMS + 1)
    }
    fn write_internal_batch(&self, records: &[(String, Value)], limit: usize) -> Result<()> {
        if records.len() > limit {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Transaction record budget exceeded",
            ));
        }
        let write = if records
            .iter()
            .all(|(key, _)| key.starts_with("credential/"))
        {
            self.db.begin_control_write()
        } else {
            self.db.begin_write()
        }
        .map_err(storage)?;
        {
            let mut table = write.open_table(RECORDS).map_err(storage)?;
            for (key, value) in records {
                valid_key(key)?;
                record_quota(&table, key)?;
                table
                    .insert(key.as_str(), encode(value)?.as_slice())
                    .map_err(storage)?;
            }
        }
        write.commit().map_err(storage)
    }
    pub(super) fn replay_key(
        &self,
        principal: &str,
        request: &Request,
        now: u64,
    ) -> Result<(String, Scope)> {
        let scope = self.verify_scope(
            request.replay_scope.as_deref().ok_or_else(|| {
                DomainError::new("REPLAY_SCOPE_INVALID", "A server-issued scope is required")
            })?,
            principal,
            now,
        )?;
        let key = request
            .idempotency_key
            .as_deref()
            .filter(|key| !key.is_empty() && key.len() <= 128)
            .ok_or_else(|| {
                DomainError::new("VALIDATION_ERROR", "A bounded idempotency key is required")
            })?;
        let namespace = encode(&(principal, &scope.id, &request.command.id, key))?;
        Ok((
            format!("receipt/{}", hex::encode(Sha256::digest(namespace))),
            scope,
        ))
    }
    /// Inspect receipt identity before resolving any mutable target or checking its current revision.
    pub fn replay(&self, principal: &str, request: &Request, now: u64) -> Result<Option<Response>> {
        self.replay_with_clock(principal, request, || Ok(now))
    }
    pub fn replay_with_clock(
        &self,
        principal: &str,
        request: &Request,
        clock: impl FnOnce() -> Result<u64>,
    ) -> Result<Option<Response>> {
        let read = self.db.begin_read().map_err(storage)?;
        let now = clock()?;
        let (key, _) = self.replay_key(principal, request, now)?;
        let table = read.open_table(RECORDS).map_err(storage)?;
        check_clock(&table, now)?;
        if let Some(value) = table.get(key.as_str()).map_err(storage)? {
            let receipt: Receipt = decode(value.value())?;
            if receipt.digest != request.structural_digest() {
                return Err(DomainError::new(
                    "IDEMPOTENCY_CONFLICT",
                    "The same scope/key names different content",
                ));
            }
            let mut response = receipt.response;
            response.request_id = request.request_id.clone();
            return Ok(Some(response));
        }
        Ok(None)
    }
    /// Caller serializes semantic acceptance; this transaction rechecks replay and commits every record with the receipt.
    pub fn commit(
        &self,
        principal: &str,
        request: &Request,
        now: u64,
        result: Value,
        records: &[(String, Value)],
    ) -> Result<Response> {
        self.commit_with_clock(principal, request, || Ok(now), result, records)
    }
    pub fn commit_with_clock(
        &self,
        principal: &str,
        request: &Request,
        clock: impl FnOnce() -> Result<u64>,
        result: Value,
        records: &[(String, Value)],
    ) -> Result<Response> {
        self.commit_records_with_clock(principal, request, clock, result, records, 64)
    }
    fn commit_records_with_clock(
        &self,
        principal: &str,
        request: &Request,
        clock: impl FnOnce() -> Result<u64>,
        result: Value,
        records: &[(String, Value)],
        record_limit: usize,
    ) -> Result<Response> {
        if records.len() > record_limit || record_limit > 129 {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Mutation record budget exceeded",
            ));
        }
        self.commit_composed_with_clock(principal, request, clock, |table, _now| {
            for (record_key, value) in records {
                valid_key(record_key)?;
                record_quota(table, record_key)?;
                table
                    .insert(record_key.as_str(), encode(value)?.as_slice())
                    .map_err(storage)?;
            }
            Ok(result)
        })
    }
    /// Accept a reviewed legacy job and its execution authorization against the transaction clock.
    pub fn accept_legacy_job_with_clock(
        &self,
        request: &Request,
        job: &Job,
        authorization: &ExecutionAuthorization,
        cancellation: &CancellationToken,
        clock: impl FnOnce() -> Result<u64>,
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
            Ok(serde_json::json!({"job_id":job.id,"state":"queued"}))
        })
    }
    /// The same replay/clock/receipt transaction kernel serves ordinary and composed mutations.
    pub(super) fn commit_composed_with_clock(
        &self,
        principal: &str,
        request: &Request,
        clock: impl FnOnce() -> Result<u64>,
        compose: impl FnOnce(&mut redb::Table<'_, &'static str, &'static [u8]>, u64) -> Result<Value>,
    ) -> Result<Response> {
        request.validate()?;
        let digest = request.structural_digest();
        let write = if request.command.id.starts_with("maintenance.") {
            self.db.begin_control_write()
        } else {
            self.db.begin_write()
        }
        .map_err(storage)?;
        let now = clock()?;
        let (key, scope) = self.replay_key(principal, request, now)?;
        let response;
        {
            let mut table = write.open_table(RECORDS).map_err(storage)?;
            check_clock(&table, now)?;
            if let Some(value) = table.get(key.as_str()).map_err(storage)? {
                let receipt: Receipt = decode(value.value())?;
                if receipt.digest != digest {
                    return Err(DomainError::new(
                        "IDEMPOTENCY_CONFLICT",
                        "Scope/key content conflict",
                    ));
                }
                let mut response = receipt.response;
                response.request_id = request.request_id.clone();
                return Ok(response);
            }
            let result = compose(&mut table, now)?;
            response = {
                let mut response = Response::success(&request.request_id, result);
                response.receipt_id = Some(Uuid::new_v4().to_string());
                response
            };
            if !response.fits_durable_result_budget() {
                return Err(DomainError::new(
                    "RESOURCE_LIMIT",
                    "Mutation result exceeds its admitted response budget before acceptance",
                ));
            }
            record_quota(&table, &key)?;
            let receipt = Receipt {
                digest,
                response: response.clone(),
                expires_at: scope.expires_at.parse().map_err(storage)?,
            };
            table
                .insert(key.as_str(), encode(&receipt)?.as_slice())
                .map_err(storage)?;
            table
                .insert("meta/clock", now.to_string().as_bytes())
                .map_err(storage)?;
        }
        write.commit().map_err(storage)?;
        Ok(response)
    }
    pub fn update_job(&self, id: &str, update: impl FnOnce(&mut Job) -> Result<()>) -> Result<Job> {
        let write = self.db.begin_write().map_err(storage)?;
        let job;
        {
            let mut table = write.open_table(RECORDS).map_err(storage)?;
            let key = format!("job/{id}");
            let mut current: Job = {
                let value = table
                    .get(key.as_str())
                    .map_err(storage)?
                    .ok_or_else(DomainError::object_not_found)?;
                decode_job(value.value())?
            };
            if current.state.terminal() {
                return Err(DomainError::new(
                    "INVALID_JOB_TRANSITION",
                    "Terminal job facts are immutable",
                ));
            }
            let immutable = (&current.id, &current.creator, &current.plan.hash);
            let identity = (
                immutable.0.clone(),
                immutable.1.clone(),
                immutable.2.clone(),
            );
            update(&mut current)?;
            if identity
                != (
                    current.id.clone(),
                    current.creator.clone(),
                    current.plan.hash.clone(),
                )
            {
                return Err(DomainError::new(
                    "INVALID_JOB_TRANSITION",
                    "Job identity/creator/plan cannot change",
                ));
            }
            if current.state == JobState::Succeeded
                && (current.artifact.is_none() || current.verification.is_none())
            {
                return Err(DomainError::new(
                    "VERIFICATION_REQUIRED",
                    "Published artifact and verification facts are required",
                ));
            }
            table
                .insert(key.as_str(), encode(&current)?.as_slice())
                .map_err(storage)?;
            job = current;
        }
        write.commit().map_err(storage)?;
        Ok(job)
    }
    pub fn execution_allowed(&self, id: &str) -> Result<()> {
        match self.inspect_execution(id)? {
            nw_domain::media_execution::StoredJob::MediaV1(_) => {
                return self.media_execution_allowed(id);
            }
            nw_domain::media_execution::StoredJob::MediaV2(_) => {
                return self.allow_mixed_execution(id).map(|_| ());
            }
            nw_domain::media_execution::StoredJob::Legacy(_) => {}
        }
        let authorization: ExecutionAuthorization =
            self.get(&format!("job-auth/{id}"))?.ok_or_else(|| {
                DomainError::new(
                    "PERMISSION_DENIED",
                    "Durable execution authorization missing",
                )
            })?;
        let job = self.inspect_job(id)?;
        if job.plan.schema_version == 2
            && nw_domain::plans::validate_requirements(&job.plan)?.data_root != self.root_id()
        {
            return Err(DomainError::new(
                "INVALID_PLAN",
                "Accepted plan belongs to another data root",
            ));
        }
        if let Some(name) = &authorization.profile {
            let profile: AccessProfile =
                self.get(&format!("profile/{name}"))?.ok_or_else(|| {
                    DomainError::new("PERMISSION_DENIED", "Execution profile removed")
                })?;
            execution_policy(&profile, &authorization, &job)?;
        }
        Ok(())
    }
    pub fn publication_fence(&self, publication: &Publication) -> Result<()> {
        let write = self.db.begin_write().map_err(storage)?;
        {
            let mut table = write.open_table(RECORDS).map_err(storage)?;
            if crate::media_execution::publication_fence(&mut table, self.root_id(), publication)? {
                drop(table);
                return write.commit().map_err(storage);
            }
            let id = &publication.job_id;
            let key = format!("job/{id}");
            let mut job: Job = {
                let value = table
                    .get(key.as_str())
                    .map_err(storage)?
                    .ok_or_else(DomainError::object_not_found)?;
                decode_job(value.value())?
            };
            if job.plan.schema_version == 2
                && nw_domain::plans::validate_requirements(&job.plan)?.data_root != self.root_id()
            {
                return Err(DomainError::new(
                    "INVALID_PLAN",
                    "Publication plan belongs to another data root",
                ));
            }
            if job.state != JobState::Verifying {
                return Err(DomainError::new(
                    "STALE_JOB_STATE",
                    "Publication requires verified execution",
                ));
            }
            if table
                .get(format!("cancel/{id}").as_str())
                .map_err(storage)?
                .is_some()
            {
                return Err(DomainError::new(
                    "CANCELLED",
                    "Cancellation committed before publication fence",
                ));
            }
            let authorization: ExecutionAuthorization = {
                let value = table
                    .get(format!("job-auth/{id}").as_str())
                    .map_err(storage)?
                    .ok_or_else(|| {
                        DomainError::new("PERMISSION_DENIED", "Execution authorization missing")
                    })?;
                decode(value.value())?
            };
            if let Some(name) = &authorization.profile {
                let profile: AccessProfile = {
                    let value = table
                        .get(format!("profile/{name}").as_str())
                        .map_err(storage)?
                        .ok_or_else(|| {
                            DomainError::new("PERMISSION_DENIED", "Execution profile missing")
                        })?;
                    decode(value.value())?
                };
                execution_policy(&profile, &authorization, &job)?;
            }
            let fence = format!("publication/{id}");
            record_quota(&table, &fence)?;
            job.state = JobState::Publishing;
            table
                .insert(key.as_str(), encode(&job)?.as_slice())
                .map_err(storage)?;
            table
                .insert(fence.as_str(), encode(publication)?.as_slice())
                .map_err(storage)?;
        }
        write.commit().map_err(storage)
    }
    pub fn published(&self, id: &str, artifact: FileIdentity, verification: String) -> Result<Job> {
        let write = self.db.begin_write().map_err(storage)?;
        let job;
        {
            let mut table = write.open_table(RECORDS).map_err(storage)?;
            let key = format!("job/{id}");
            let mut current: Job = {
                let value = table
                    .get(key.as_str())
                    .map_err(storage)?
                    .ok_or_else(DomainError::object_not_found)?;
                decode_job(value.value())?
            };
            if current.state != JobState::Publishing {
                return Err(DomainError::new(
                    "STALE_JOB_STATE",
                    "Published result requires a durable publication fence",
                ));
            }
            let publication_key = format!("publication/{id}");
            let mut publication: Publication = {
                let value = table
                    .get(publication_key.as_str())
                    .map_err(storage)?
                    .ok_or_else(|| {
                        DomainError::new("VERIFICATION_REQUIRED", "Publication journal missing")
                    })?;
                decode(value.value())?
            };
            if publication.output != artifact.path
                || publication.identity.bytes != artifact.bytes
                || publication.identity.sha256 != artifact.sha256
                || publication.verified != verification
            {
                return Err(DomainError::new(
                    "VERIFICATION_FAILED",
                    "Published identity or verification differs from verified staging",
                ));
            }
            current.state = JobState::Succeeded;
            if current.plan.reviewed_output_replacement().is_some()
                && current.error.as_ref().map(|error| error.code.as_str())
                    == Some("REPLACEMENT_RECOVERY_REQUIRED")
            {
                current.error = None;
            }
            current.artifact = Some(artifact);
            current.verification = Some(verification);
            publication.published = true;
            table
                .insert(key.as_str(), encode(&current)?.as_slice())
                .map_err(storage)?;
            table
                .insert(publication_key.as_str(), encode(&publication)?.as_slice())
                .map_err(storage)?;
            job = current;
        }
        write.commit().map_err(storage)?;
        Ok(job)
    }
}
