//! Accepted stopped restoration: independent archives, atomic overlay+B, forward-only exposure.
mod evidence;
mod installation;
mod recovery;

use crate::{
    RECORDS, Store, copies, decode, encode,
    generations::{self, Activation, GenerationLocation, RootLease},
    media_generations::{Enablement, LifecycleTiming, prefix_digest, raw_hash},
    records::record_quota,
    restoration_control::{self as control, ExposureBarrier},
    storage, versions,
};
use nw_domain::{
    DomainError, Result,
    commands::{Request, Response},
    maintenance::media_lifecycle::{
        EnablementPhase, GenerationRestorationPlan, GenerationRestorationRecord, RestorationKind,
        RestorationSubmitInput,
    },
};
use nw_platform::{files, generation_restoration::QualifiedDirectory, security};
use redb::{ReadableDatabase, ReadableTable};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

pub(crate) use evidence::{validate_continuity, validate_source_snapshot, verify_authority};
pub(crate) use recovery::{complete_observation, expose_prefix, repair_owned_suffix};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ArchivedActivation {
    pub name: String,
    pub sha256: String,
    pub activation: Activation,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Authority {
    pub schema_version: u32,
    pub record: GenerationRestorationRecord,
    pub operation: Enablement,
    pub source_location: GenerationLocation,
    pub source_prestate: versions::GenerationFacts,
    pub promoted_archive: versions::GenerationFacts,
    pub barrier: ExposureBarrier,
    pub history: Vec<ArchivedActivation>,
}
fn refused(message: impl Into<String>) -> DomainError {
    DomainError::new("RESTORATION_REFUSED", message)
}
fn open_closed(path: &Path) -> Result<redb::ReadOnlyDatabase> {
    redb::Database::builder()
        .set_cache_size(8 * 1024 * 1024)
        .open_read_only(path.join("store.redb"))
        .map_err(versions::database_error)
}
fn operation_path(lease: &RootLease, id: &str) -> Result<PathBuf> {
    nw_domain::projects::validate_id(id)?;
    Ok(lease.state().join("generation-workspaces").join(id))
}

fn authority_name(kind: RestorationKind) -> &'static str {
    match kind.schema_version() {
        1 => "restoration-authority.json",
        _ => "mixed-restoration-authority.json",
    }
}
fn verify_copy(path: &Path) -> Result<versions::GenerationFacts> {
    let mut timing = LifecycleTiming::start("Read immutable archive proof and physical hash");
    let manifest: copies::CopyManifest =
        decode(&security::read_private(&path.join("copy.json"), 65536)?)?;
    let identity = files::identity(&path.join("store.redb"), &CancellationToken::new())?;
    timing.advance("Inspect immutable archive raw records");
    let facts = versions::inspect_closed(path)?;
    if identity.sha256 != manifest.source_file_sha256
        || identity.bytes != manifest.source_file_bytes
        || facts != manifest.source
    {
        return Err(refused(
            "Independent archive no longer matches its immutable copy proof",
        ));
    }
    let complete: serde_json::Value =
        decode(&security::read_private(&path.join("complete.json"), 65536)?)?;
    if complete["store_sha256"].as_str() != Some(identity.sha256.as_str())
        || complete["records_sha256"].as_str() != Some(facts.records_sha256.as_str())
    {
        return Err(refused("Independent archive completion proof differs"));
    }
    Ok(facts)
}
fn reserve_restoration(lease: &RootLease, source: u64, promoted: u64) -> Result<u64> {
    let additional = source
        .checked_add(promoted)
        .and_then(|bytes| bytes.checked_mul(2))
        .and_then(|bytes| bytes.checked_add(64 * 1024 * 1024))
        .ok_or_else(|| refused("Restoration aggregate space estimate overflow"))?;
    if source == 0
        || promoted == 0
        || source > versions::MAX_GENERATION_BYTES
        || promoted > versions::MAX_GENERATION_BYTES
        || fs2::available_space(lease.state()).map_err(storage)? < additional
    {
        return Err(DomainError::new(
            "SCRATCH_EXHAUSTED",
            "Independent source/promoted archives, overlay and control COW headroom do not fit",
        ));
    }
    Ok(additional)
}
impl Store {
    pub(crate) fn has_restored_enablement(&self, id: &str) -> Result<bool> {
        let mut restored = false;
        self.visit::<ExposureBarrier>("restoration-control/", |barrier| {
            if barrier.root_id != self.root_id() || barrier.schema_version != 1 {
                return Err(refused("Retained restoration barrier identity differs"));
            }
            restored |= barrier.enablement_id == id;
            Ok(())
        })?;
        Ok(restored)
    }
    pub fn prepare_media_restoration(
        &self,
        lease: &RootLease,
        enablement_id: &str,
        initialization: bool,
        build: &str,
        clock: impl Fn() -> Result<u64>,
    ) -> Result<GenerationRestorationPlan> {
        let operation = self.enablement(enablement_id, initialization)?;
        self.prepare_restoration(lease, operation, build, clock)
    }

    pub fn prepare_mixed_restoration(
        &self,
        lease: &RootLease,
        enablement_id: &str,
        build: &str,
        clock: impl Fn() -> Result<u64>,
    ) -> Result<GenerationRestorationPlan> {
        let operation = self.mixed_enablement(enablement_id)?;
        self.prepare_restoration(lease, operation, build, clock)
    }

    fn prepare_restoration(
        &self,
        lease: &RootLease,
        operation: Enablement,
        build: &str,
        clock: impl Fn() -> Result<u64>,
    ) -> Result<GenerationRestorationPlan> {
        let mut timing = LifecycleTiming::start("Validate restoration lineage and workspace");
        if self.pending_migration()?.is_some() || self.pending_media_maintenance()? {
            return Err(DomainError::new(
                "OWNER_BUSY",
                "Accepted maintenance must finish before restoration review",
            ));
        }
        let restoration_id = copies::restoration_slot(lease, &operation.id)?;
        let kind = operation.restoration_kind();
        if operation.phase != EnablementPhase::Succeeded {
            return Err(refused("Restoration requires completed genuine enablement"));
        }
        let history = generations::activations(lease.root())?;
        let prefix = operation.source_sequence as usize;
        if prefix == 0
            || prefix >= history.len()
            || history[prefix].0.id != operation.activation_id
            || prefix_digest(&history[..prefix]) != operation.source_prefix_sha256
            || history[..prefix].iter().any(|(entry, _)| {
                let capabilities = &entry.required_capabilities;
                let legacy = capabilities
                    .iter()
                    .all(|cap| generations::CURRENT_CAPABILITIES.contains(&cap.as_str()));
                let media_v1 = operation.mixed_media
                    && nw_domain::maintenance::media_v2::exact_capabilities(
                        capabilities,
                        nw_domain::maintenance::promotion::MEDIA_V1_CAPABILITIES,
                    );
                !(legacy || media_v1)
            })
        {
            return Err(refused(
                "Restoration requires the original nonempty compatible prefix and real incompatible successor",
            ));
        }
        if lease.selection()?.activation_id.as_deref() != Some(operation.activation_id.as_str()) {
            return Err(refused(
                "A later active generation requires its own reviewed restoration",
            ));
        }
        self.validate_migration_records_for_media()?;
        timing.advance("Close restoration target and qualify source");
        self.close_generation(lease)?;
        let result = (|| {
            let source = operation.source_path(lease)?;
            self.db.retain_existing_lock(&source)?;
            QualifiedDirectory::open(&source)?;
            QualifiedDirectory::open(&lease.state().join("activations"))?;
            let baseline = operation_path(lease, &operation.id)?.join("rollback");
            timing.advance("Verify restoration baseline archive");
            let baseline_facts = verify_copy(&baseline)?;
            if baseline_facts.records_sha256 != operation.source_records_sha256
                || baseline_facts.record_count != operation.source_records
            {
                return Err(refused(
                    "Original rollback snapshot differs from accepted enablement",
                ));
            }
            timing.advance("Inspect restoration source and promoted raw records");
            let source_facts = versions::inspect_closed(&source)?;
            let promoted_facts = versions::inspect_closed(&self.generation_path()?)?;
            timing.advance("Validate restoration prestate and space admission");
            let baseline_db = open_closed(&baseline)?;
            let source_db = open_closed(&source)?;
            let promoted_db = open_closed(&self.generation_path()?)?;
            let baseline_read = baseline_db.begin_read().map_err(storage)?;
            let source_read = source_db.begin_read().map_err(storage)?;
            let promoted_read = promoted_db.begin_read().map_err(storage)?;
            control::validate_prestate(
                &baseline_read.open_table(RECORDS).map_err(storage)?,
                &source_read.open_table(RECORDS).map_err(storage)?,
                &promoted_read.open_table(RECORDS).map_err(storage)?,
                &operation,
                None,
            )?;
            let additional = reserve_restoration(
                lease,
                source_facts.store_bytes.parse().map_err(storage)?,
                promoted_facts.store_bytes.parse().map_err(storage)?,
            )?;
            let now = clock()?;
            let mut plan = GenerationRestorationPlan {
                schema_version: kind.schema_version(),
                kind,
                id: restoration_id,
                hash: String::new(),
                enablement_id: operation.id,
                root_id: self.root_id().into(),
                source_generation: operation.source_generation,
                source_activation_id: operation.source_activation_id,
                source_operation_id: operation.source_operation_id,
                source_guard_revision: operation.source_revision,
                prefix_count: prefix as u32,
                prefix_sha256: prefix_digest(&history[..prefix]),
                fenced_activation_id: operation.activation_id,
                history_sha256: prefix_digest(&history),
                history_count: history.len() as u32,
                source_records_sha256: source_facts.records_sha256,
                promoted_records_sha256: promoted_facts.records_sha256,
                source_bytes: source_facts.store_bytes,
                promoted_bytes: promoted_facts.store_bytes,
                estimated_additional_bytes: additional.to_string(),
                application_build: build.into(),
                created_at: now.to_string(),
                expires_at: now
                    .checked_add(300)
                    .ok_or_else(|| refused("Review clock overflow"))?
                    .to_string(),
            };
            plan.hash = plan.digest()?;
            Ok(plan)
        })();
        timing.advance("Reattach reviewed restoration target");
        let reopened = self.reopen_current_generation(lease);
        match (result, reopened) {
            (Ok(plan), Ok(())) => Ok(plan),
            (Err(error), _) | (_, Err(error)) => Err(error),
        }
    }
    pub fn accept_media_restoration(
        &self,
        lease: &RootLease,
        principal: &str,
        request: &Request,
        initialization: bool,
        build: &str,
        clock: impl Fn() -> Result<u64>,
    ) -> Result<Response> {
        let expected = if initialization {
            "maintenance.initialization.restore.accept"
        } else {
            "maintenance.promotion.restore.accept"
        };
        if request.command.id != expected {
            return Err(refused("Restoration command identity differs"));
        }
        let kind = if initialization {
            RestorationKind::InitializationRestorationV1
        } else {
            RestorationKind::GenerationPromotionRestorationV1
        };
        self.accept_restoration(lease, principal, request, build, &clock, |plan| {
            if plan.kind != kind {
                return Err(refused("Restoration review kind differs"));
            }
            self.enablement(&plan.enablement_id, initialization)
        })
    }

    pub fn accept_mixed_restoration(
        &self,
        lease: &RootLease,
        principal: &str,
        request: &Request,
        build: &str,
        clock: impl Fn() -> Result<u64>,
    ) -> Result<Response> {
        if request.command.id != "maintenance.media_v2.restore.accept" {
            return Err(refused("Mixed restoration command identity differs"));
        }
        self.accept_restoration(lease, principal, request, build, &clock, |plan| {
            if plan.schema_version != 2 {
                return Err(refused("Mixed restoration review version differs"));
            }
            self.mixed_enablement(&plan.enablement_id)
        })
    }

    fn accept_restoration(
        &self,
        lease: &RootLease,
        principal: &str,
        request: &Request,
        build: &str,
        clock: impl Fn() -> Result<u64>,
        load: impl FnOnce(&GenerationRestorationPlan) -> Result<Enablement>,
    ) -> Result<Response> {
        if let Some(replay) = self.replay_with_clock(principal, request, &clock)? {
            return Ok(replay);
        }
        let input: RestorationSubmitInput = nw_domain::commands::parse(request.params.clone())?;
        let plan = input.plan;
        plan.validate_hash()?;
        if plan.application_build != build
            || plan.root_id != self.root_id()
            || !nw_domain::media_execution::review_current(
                &plan.created_at,
                &plan.expires_at,
                clock()?,
            )?
        {
            return Err(refused(
                "Restoration review kind, root, build or lifetime differs",
            ));
        }
        let mut timing = LifecycleTiming::start("Revalidate restoration review");
        let mut current = self.prepare_restoration(lease, load(&plan)?, build, &clock)?;
        // Physical allocator length may change on reopen; full raw snapshots and actual
        // current copy-space admission above remain authoritative freshness evidence.
        current.source_bytes = plan.source_bytes.clone();
        current.promoted_bytes = plan.promoted_bytes.clone();
        current.estimated_additional_bytes = plan.estimated_additional_bytes.clone();
        if current.id != plan.id || current.digest()? != plan.hash {
            return Err(refused("Reviewed restoration source/history changed"));
        }
        let (receipt_key, _) = self.replay_key(principal, request, clock()?)?;
        timing.advance("Commit restoration receipt and pending record");
        let response = self.commit_composed_with_clock(principal, request, &clock, |table, now| {
            if copies::restoration_slot(lease, &plan.enablement_id)? != plan.id { return Err(refused("Restoration reservation changed")); }
            if !nw_domain::media_execution::review_current(&plan.created_at, &plan.expires_at, now)?
                || raw_hash(table)?.1 != plan.promoted_records_sha256
            {
                return Err(refused("Restoration source changed or expired before acceptance"));
            }
            let record = GenerationRestorationRecord {
                schema_version: plan.schema_version, id: plan.id.clone(), creator: principal.into(),
                receipt_key: receipt_key.clone(), request_digest: request.structural_digest(),
                plan: plan.clone(), accepted_at: now.to_string(),
            };
            let key = format!("generation-restoration/{}", plan.id);
            record_quota(table, &key)?;
            if table.get(key.as_str()).map_err(storage)?.is_some() { return Err(refused("Restoration identity already exists")); }
            table.insert(key.as_str(), encode(&record)?.as_slice()).map_err(storage)?;
            table.insert("meta/pending-restoration", plan.id.as_bytes()).map_err(storage)?;
            Ok(serde_json::json!({"restoration_id":plan.id,"source_generation":plan.source_generation,"state":"accepted"}))
        })?;
        timing.advance("Recover accepted restoration");
        if let Err(error) = self.recover_media_restoration(lease) {
            tracing::warn!(code=%error.code, "Accepted restoration remains pending; no source rewind is permitted after B");
        }
        Ok(response)
    }
    pub fn inspect_media_restoration(&self, id: &str) -> Result<GenerationRestorationRecord> {
        nw_domain::projects::validate_id(id)?;
        let record: GenerationRestorationRecord = self
            .get(&format!("generation-restoration/{id}"))?
            .ok_or_else(DomainError::object_not_found)?;
        record.plan.validate_hash()?;
        if record.schema_version != record.plan.schema_version
            || record.id != id
            || record.plan.id != id
            || record.plan.root_id != self.root_id()
        {
            return Err(refused("Restoration record identity differs"));
        }
        Ok(record)
    }
    pub fn media_restoration_status(&self, id: &str) -> Result<&'static str> {
        self.inspect_media_restoration(id)?;
        let read = self.db.begin_read().map_err(storage)?;
        let table = read.open_table(RECORDS).map_err(storage)?;
        let barrier = table
            .get(format!("restoration-control/{id}").as_str())
            .map_err(storage)?;
        if let Some(barrier) = barrier {
            let barrier: ExposureBarrier = decode(barrier.value())?;
            if barrier.schema_version != 1
                || barrier.restoration_id != id
                || barrier.root_id != self.root_id()
            {
                return Err(refused(
                    "Restoration inspection found contradictory barrier identity",
                ));
            }
            return Ok("armed");
        }
        Ok("accepted")
    }
    pub fn recover_media_restoration(&self, lease: &RootLease) -> Result<()> {
        let id = {
            let read = self.db.begin_read().map_err(storage)?;
            let table = read.open_table(RECORDS).map_err(storage)?;
            table
                .get("meta/pending-restoration")
                .map_err(storage)?
                .map(|row| String::from_utf8(row.value().to_vec()).map_err(storage))
                .transpose()?
        };
        let Some(id) = id else {
            return Ok(());
        };
        let mut timing = LifecycleTiming::start("Read accepted restoration and close target");
        let record = self.inspect_media_restoration(&id)?;
        let operation = if record.plan.schema_version == 2 {
            self.mixed_enablement(&record.plan.enablement_id)?
        } else {
            self.enablement(
                &record.plan.enablement_id,
                record.plan.kind == RestorationKind::InitializationRestorationV1,
            )?
        };
        if operation.restoration_kind() != record.plan.kind {
            return Err(refused("Restoration journal does not match its enablement"));
        }
        self.close_generation(lease)?;
        let recovered = (|| {
            timing.advance("Prepare independent restoration authority");
            let authority = self.prepare_restoration_authority(lease, &record, &operation)?;
            timing.advance("Install and classify restoration exposure barrier");
            self.install_restoration_overlay(lease, &authority)?;
            timing.advance("Expose compatible prefix and retain observation");
            expose_prefix(lease, &authority)?;
            complete_observation(lease, &authority)?;
            timing.advance("Attach restored source selection");
            self.attach_media_selection(lease)
        })();
        if let Err(error) = recovered {
            // Reattach the currently selected complete generation, never a saved baseline.
            self.attach_media_selection(lease)?;
            return Err(error);
        }
        Ok(())
    }
}
