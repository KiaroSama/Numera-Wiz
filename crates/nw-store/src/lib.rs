//! Single-writer, bounded durable acceptance primitives. Policy stays in the service.
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use nw_domain::{
    DomainError, Result,
    commands::{Request, Response, SubmitInput},
    records::{Job, JobState},
};
use nw_platform::files::{RootLock, private_root};
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::path::Path;
use uuid::Uuid;
const RECORDS: TableDefinition<&str, &[u8]> = TableDefinition::new("versioned_records");
// Older readers must refuse records whose timestamp policies/facts they could discard.
const STORE_SCHEMA: &[u8] = b"2";
const MAX_RECORD: usize = 8 * 1024 * 1024;
const SCOPE_TTL: u64 = 7 * 24 * 3600;
mod adoption;
mod control_backend;
pub mod copies;
pub mod generations;
mod initialization;
mod live;
mod media_execution;
mod media_execution_v2;
pub use media_execution_v2::{MixedAcceptance, MixedExecution};
mod media_generations;
mod media_generations_v2;
pub mod migrations;
mod profiles;
pub mod projects;
mod promotions;
mod records;
pub use records::ReviewedReplacementFence;
mod restoration_control;
mod restoration_legacy;
mod restorations;
pub mod versions;
fn storage(error: impl std::fmt::Display) -> DomainError {
    DomainError::new("STORAGE_ERROR", error.to_string())
}
fn encode(value: &impl Serialize) -> Result<Vec<u8>> {
    let bytes = serde_json::to_vec(value).map_err(storage)?;
    if bytes.len() > MAX_RECORD {
        return Err(DomainError::new(
            "RESOURCE_LIMIT",
            "Durable record exceeds 8 MiB",
        ));
    }
    Ok(bytes)
}
fn check_record_decode_size(bytes: &[u8]) -> Result<()> {
    if bytes.len() > MAX_RECORD {
        return Err(DomainError::new(
            "RESOURCE_LIMIT",
            "Stored record exceeds its admitted budget",
        ));
    }
    Ok(())
}
fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    check_record_decode_size(bytes)?;
    serde_json::from_slice(bytes).map_err(storage)
}
#[derive(Serialize, Deserialize)]
struct Scope {
    id: String,
    principal: String,
    root: String,
    issued_at: String,
    expires_at: String,
}
#[derive(Serialize, Deserialize)]
struct Receipt {
    digest: String,
    response: Response,
    #[serde(default)]
    expires_at: u64,
}
pub struct Store {
    db: live::DatabaseSlot,
    root_id: String,
    signing_key: Vec<u8>,
    #[cfg(test)]
    project_fail_after_rows: std::sync::atomic::AtomicBool,
}
impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let root = private_root(path)?;
        let lock = RootLock::acquire(&root)?;
        Self::open_owned(root, lock)
    }
    pub fn open_selected(lease: &generations::RootLease) -> Result<Self> {
        let selection = lease.selection()?;
        let path = lease.path(&selection)?;
        if selection.activation_id.is_some()
            && !path.join("store.redb").try_exists().map_err(storage)?
        {
            return Err(DomainError::new(
                "STORE_RECOVERY_REQUIRED",
                "Selected generation is missing; no file was initialized",
            ));
        }
        let root = private_root(&path)?;
        let lock = match lease.take_generation_guard(&root)? {
            Some(lock) => lock,
            None => RootLock::acquire(&root)?,
        };
        let store = Self::open_owned(root, lock)?;
        store
            .db
            .retain_transferred_guards(lease.take_historical_guards()?)?;
        if selection
            .root_id
            .as_deref()
            .is_some_and(|id| id != store.root_id())
        {
            return Err(DomainError::new(
                "OWNER_IDENTITY_CONFLICT",
                "Selected generation root differs",
            ));
        }
        Ok(store)
    }
    fn open_owned(root: std::path::PathBuf, lock: RootLock) -> Result<Self> {
        let file = root.join("store.redb");
        let fresh = !file.try_exists().map_err(storage)?;
        if !fresh {
            versions::preflight_existing(&root)?;
        }
        let db = Database::builder()
            .set_cache_size(8 * 1024 * 1024)
            .create(file)
            .map_err(storage)?;
        if fresh {
            let write = db.begin_write().map_err(storage)?;
            {
                let mut table = write.open_table(RECORDS).map_err(storage)?;
                let root_id = Uuid::new_v4().to_string();
                let mut key = Uuid::new_v4().as_bytes().to_vec();
                key.extend_from_slice(Uuid::new_v4().as_bytes());
                table.insert("meta/schema", STORE_SCHEMA).map_err(storage)?;
                table
                    .insert("meta/root", root_id.as_bytes())
                    .map_err(storage)?;
                table
                    .insert("meta/signing-key", key.as_slice())
                    .map_err(storage)?;
                table
                    .insert("meta/clock", b"0".as_slice())
                    .map_err(storage)?;
            }
            write.commit().map_err(storage)?;
        }
        let read = db.begin_read().map_err(storage)?;
        let table = read.open_table(RECORDS).map_err(|_| {
            DomainError::new(
                "STORE_SCHEMA_UNSUPPORTED",
                "Existing store has no recognized metadata; refusing empty reinitialization",
            )
        })?;
        if table
            .get("meta/schema")
            .map_err(storage)?
            .map(|v| v.value().to_vec())
            .is_none_or(|version| ![b"2".as_slice(), b"3".as_slice()].contains(&version.as_slice()))
        {
            return Err(DomainError::new(
                "STORE_SCHEMA_UNSUPPORTED",
                "Store schema is not supported; no replacement generation was initialized",
            ));
        }
        let root_id = String::from_utf8(
            table
                .get("meta/root")
                .map_err(storage)?
                .ok_or_else(|| storage("Root identity missing"))?
                .value()
                .to_vec(),
        )
        .map_err(storage)?;
        let signing_key = table
            .get("meta/signing-key")
            .map_err(storage)?
            .ok_or_else(|| storage("Scope signing key missing"))?
            .value()
            .to_vec();
        let capabilities: Vec<String> = table
            .get("meta/required-capabilities")
            .map_err(storage)?
            .map(|row| decode(row.value()))
            .transpose()?
            .unwrap_or_default();
        let media_floor = capabilities
            .iter()
            .any(|capability| capability == "media_execution.v1");
        drop(table);
        drop(read);
        if signing_key.len() != 32 {
            return Err(storage("Invalid stored signing-key length"));
        }
        let track_adoption = adoption::enabled(&db)?;
        let store = Self {
            db: live::DatabaseSlot::new(db, root.clone(), lock, track_adoption),
            root_id,
            signing_key,
            #[cfg(test)]
            project_fail_after_rows: std::sync::atomic::AtomicBool::new(false),
        };
        if media_floor {
            store.visit::<nw_domain::access::AccessProfile>("profile/", |profile| {
                if profile.schema_version != 2 || profile.revision == 0 || profile.principal.is_empty() {
                    return Err(DomainError::new("STORE_RECOVERY_REQUIRED", "Media floor profile baseline requires explicit recovery before any profile write"));
                }
                Ok(())
            })?;
        } else {
            store.upgrade_access_profiles()?;
        }
        Ok(store)
    }
    pub fn root_id(&self) -> &str {
        &self.root_id
    }
    pub fn issue_scope(&self, principal: &str, now: u64) -> Result<String> {
        self.issue_scope_with_clock(principal, || Ok(now))
    }
    pub fn issue_scope_with_clock(
        &self,
        principal: &str,
        clock: impl FnOnce() -> Result<u64>,
    ) -> Result<String> {
        if principal.is_empty() || principal.len() > 128 {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "Invalid authenticated principal identity",
            ));
        }
        let write = self.db.begin_control_write().map_err(storage)?;
        let now = clock()?;
        let expires = now.checked_add(SCOPE_TTL).ok_or_else(|| {
            DomainError::new("VALIDATION_ERROR", "Clock exceeds supported scope range")
        })?;
        {
            let mut table = write.open_table(RECORDS).map_err(storage)?;
            check_clock(&table, now)?;
            let quota_key = format!(
                "scope-rate/{}",
                hex::encode(Sha256::digest(principal.as_bytes()))
            );
            let current: Option<(u64, u32)> = table
                .get(quota_key.as_str())
                .map_err(storage)?
                .map(|value| decode(value.value()))
                .transpose()?;
            let window = now / 3600;
            let count = current
                .filter(|(previous, _)| *previous == window)
                .map_or(0, |(_, count)| count);
            if count >= 32 {
                return Err(DomainError::new(
                    "RESOURCE_LIMIT",
                    "Replay-scope bootstrap is limited to 32 scopes per principal per hour",
                ));
            }
            records::record_quota(&table, &quota_key)?;
            table
                .insert(quota_key.as_str(), encode(&(window, count + 1))?.as_slice())
                .map_err(storage)?;
            table
                .insert("meta/clock", now.to_string().as_bytes())
                .map_err(storage)?;
        }
        write.commit().map_err(storage)?;
        let payload = encode(&Scope {
            id: Uuid::new_v4().to_string(),
            principal: principal.into(),
            root: self.root_id.clone(),
            issued_at: now.to_string(),
            expires_at: expires.to_string(),
        })?;
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.signing_key).map_err(storage)?;
        mac.update(&payload);
        Ok(format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(&payload),
            URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
        ))
    }
    fn verify_scope(&self, token: &str, principal: &str, now: u64) -> Result<Scope> {
        let invalid = || {
            DomainError::new(
                "REPLAY_SCOPE_INVALID",
                "Replay scope does not match the authenticated principal/root/signature",
            )
        };
        if token.len() > 2048 {
            return Err(invalid());
        }
        let (payload, signature) = token.split_once('.').ok_or_else(invalid)?;
        let payload = URL_SAFE_NO_PAD.decode(payload).map_err(|_| invalid())?;
        let signature = URL_SAFE_NO_PAD.decode(signature).map_err(|_| invalid())?;
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.signing_key).map_err(|_| invalid())?;
        mac.update(&payload);
        mac.verify_slice(&signature).map_err(|_| invalid())?;
        let scope: Scope = decode(&payload).map_err(|_| invalid())?;
        if scope.root != self.root_id || scope.principal != principal {
            return Err(invalid());
        }
        let expires = scope.expires_at.parse::<u64>().map_err(|_| invalid())?;
        let issued = scope.issued_at.parse::<u64>().map_err(|_| invalid())?;
        if now < issued {
            return Err(DomainError::new(
                "REPLAY_SCOPE_INVALID",
                "Clock rollback detected; scope acceptance is blocked",
            ));
        }
        if now >= expires {
            return Err(DomainError::new(
                "REPLAY_SCOPE_EXPIRED",
                "Expired scopes never authorize fresh execution",
            ));
        }
        Ok(scope)
    }
    /// Commit the queued job and immutable receipt together; replay precedes target validation.
    pub fn accept_job(
        &self,
        principal: &str,
        request: &Request,
        job: &Job,
        now: u64,
    ) -> Result<Response> {
        request.validate()?;
        if request.command.id != "jobs.submit" {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "This acceptance primitive owns jobs.submit only",
            ));
        }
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
            .filter(|k| !k.is_empty() && k.len() <= 128)
            .ok_or_else(|| {
                DomainError::new("VALIDATION_ERROR", "A bounded idempotency key is required")
            })?;
        let receipt_key = format!(
            "receipt/{}",
            hex::encode(Sha256::digest(encode(&(
                principal,
                scope.id,
                &request.command.id,
                key
            ))?))
        );
        let digest = request.structural_digest();
        let write = self.db.begin_write().map_err(storage)?;
        let response;
        {
            let mut table = write.open_table(RECORDS).map_err(storage)?;
            check_clock(&table, now)?;
            if let Some(bytes) = table.get(receipt_key.as_str()).map_err(storage)? {
                let receipt: Receipt = decode(bytes.value())?;
                if receipt.digest != digest {
                    return Err(DomainError::new(
                        "IDEMPOTENCY_CONFLICT",
                        "The same scope/key names a different structural request",
                    ));
                }
                let mut replay = receipt.response;
                replay.request_id = request.request_id.clone();
                tracing::debug!(
                    "Returning the existing durable receipt without revalidating its old target"
                );
                return Ok(replay);
            }
            let params: SubmitInput = nw_domain::commands::parse(request.params.clone())?;
            if job.creator != principal
                || job.state != JobState::Queued
                || params.plan_id != job.plan.id
                || params.plan_hash != job.plan.hash
            {
                return Err(DomainError::new(
                    "INVALID_ACCEPTANCE",
                    "New job must match the accepting principal and frozen queued plan",
                ));
            }
            let job_key = format!("job/{}", job.id);
            if table.get(job_key.as_str()).map_err(storage)?.is_some() {
                return Err(DomainError::new(
                    "OBJECT_CONFLICT",
                    "Job identity already exists",
                ));
            }
            response = {
                let mut value = Response::success(
                    &request.request_id,
                    serde_json::json!({"job_id":job.id,"state":"queued"}),
                );
                value.receipt_id = Some(Uuid::new_v4().to_string());
                value
            };
            if !response.fits_durable_result_budget() {
                return Err(DomainError::new(
                    "RESOURCE_LIMIT",
                    "Mutation result exceeds its admitted response budget before acceptance",
                ));
            }
            records::record_quota(&table, &job_key)?;
            table
                .insert(job_key.as_str(), encode(job)?.as_slice())
                .map_err(storage)?;
            records::record_quota(&table, &receipt_key)?;
            table
                .insert(
                    receipt_key.as_str(),
                    encode(&Receipt {
                        digest,
                        response: response.clone(),
                        expires_at: scope.expires_at.parse().map_err(storage)?,
                    })?
                    .as_slice(),
                )
                .map_err(storage)?;
            table
                .insert("meta/clock", now.to_string().as_bytes())
                .map_err(storage)?;
        }
        write.commit().map_err(storage)?;
        Ok(response)
    }
    pub fn inspect_job(&self, id: &str) -> Result<Job> {
        let read = self.db.begin_read().map_err(storage)?;
        let table = read.open_table(RECORDS).map_err(storage)?;
        let key = format!("job/{id}");
        let value = table
            .get(key.as_str())
            .map_err(storage)?
            .ok_or_else(DomainError::object_not_found)?;
        records::decode_job(value.value())
    }
    pub fn transition_job(&self, id: &str, expected: JobState, next: JobState) -> Result<Job> {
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
                records::decode_job(value.value())?
            };
            if current.state != expected {
                return Err(DomainError::new(
                    "STALE_JOB_STATE",
                    "Job state changed before the guarded transition",
                ));
            }
            let valid = matches!(
                (&current.state, &next),
                (JobState::Queued, JobState::Running | JobState::Cancelled)
                    | (
                        JobState::Running,
                        JobState::Verifying
                            | JobState::Failed
                            | JobState::Cancelled
                            | JobState::Interrupted
                    )
                    | (
                        JobState::Verifying,
                        JobState::Publishing
                            | JobState::Failed
                            | JobState::Cancelled
                            | JobState::Interrupted
                    )
                    | (JobState::Publishing, JobState::Succeeded | JobState::Failed)
            );
            if !valid {
                return Err(DomainError::new(
                    if current.state == JobState::Publishing {
                        "CANCELLATION_TOO_LATE"
                    } else {
                        "INVALID_JOB_TRANSITION"
                    },
                    "Terminal facts are immutable; a retry requires a new linked job",
                ));
            }
            if next == JobState::Succeeded
                && (current.artifact.is_none() || current.verification.is_none())
            {
                return Err(DomainError::new(
                    "VERIFICATION_REQUIRED",
                    "A terminal success requires verified publication facts",
                ));
            }
            current.state = next;
            records::legacy_reservation::retire(&mut table, self.root_id(), &current)?;
            table
                .insert(key.as_str(), encode(&current)?.as_slice())
                .map_err(storage)?;
            job = current;
        }
        write.commit().map_err(storage)?;
        Ok(job)
    }
}
fn check_clock(table: &impl ReadableTable<&'static str, &'static [u8]>, now: u64) -> Result<()> {
    let previous = table
        .get("meta/clock")
        .map_err(storage)?
        .ok_or_else(|| storage("Clock guard missing"))?;
    let previous = std::str::from_utf8(previous.value())
        .map_err(storage)?
        .parse::<u64>()
        .map_err(storage)?;
    if now < previous {
        return Err(DomainError::new(
            "REPLAY_SCOPE_INVALID",
            "Clock rollback detected; durable acceptance is blocked",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod test_cases;

#[cfg(test)]
mod tests {
    #[test]
    fn scope_issuance_samples_time_after_waiting_for_the_writer() {
        super::test_cases::scope_issuance_samples_time_after_waiting_for_the_writer();
    }

    #[test]
    fn full_bounded_batch_and_receipt_commit_together_and_replay_ignores_new_targets() {
        super::test_cases::full_bounded_batch_and_receipt_commit_together_and_replay_ignores_new_targets();
    }

    #[test]
    fn late_child_failure_rolls_back_every_job_group_and_receipt_before_a_safe_retry() {
        super::test_cases::late_child_failure_rolls_back_every_job_group_and_receipt_before_a_safe_retry();
    }

    #[test]
    fn batch_cancellation_journals_requests_without_claiming_a_running_writer_stopped() {
        super::test_cases::batch_cancellation_journals_requests_without_claiming_a_running_writer_stopped();
    }

    #[test]
    fn receipt_and_queued_job_survive_restart_and_replay_precedes_target_validation() {
        super::test_cases::receipt_and_queued_job_survive_restart_and_replay_precedes_target_validation();
    }

    #[test]
    fn scope_is_bound_to_principal_root_expiry_and_monotonic_clock() {
        super::test_cases::scope_is_bound_to_principal_root_expiry_and_monotonic_clock();
    }

    #[test]
    fn single_owner_and_terminal_state_guards_are_enforced() {
        super::test_cases::single_owner_and_terminal_state_guards_are_enforced();
    }

    #[test]
    fn version_one_roots_are_preserved_for_an_explicit_generation_migration() {
        super::test_cases::version_one_roots_are_preserved_for_an_explicit_generation_migration();
    }

    #[test]
    fn unsupported_store_schema_is_never_reinitialized() {
        super::test_cases::unsupported_store_schema_is_never_reinitialized();
    }

    #[test]
    fn additive_policy_revisions_preserve_accepted_work_but_revocation_blocks_the_atomic_fence() {
        super::test_cases::additive_policy_revisions_preserve_accepted_work_but_revocation_blocks_the_atomic_fence();
    }

    #[test]
    fn oversized_reply_is_rejected_before_any_mutation_or_receipt_commits() {
        super::test_cases::oversized_reply_is_rejected_before_any_mutation_or_receipt_commits();
    }

    #[test]
    fn profile_quota_rejects_only_new_records_and_keeps_existing_policy_writable() {
        super::test_cases::profile_quota_rejects_only_new_records_and_keeps_existing_policy_writable();
    }
}
