//! Build the immutable authority and install the accepted restoration overlay.
use super::evidence::write_fact;
use super::{
    ArchivedActivation, Authority, authority_name, open_closed, operation_path, refused,
    validate_continuity, verify_authority, verify_copy,
};
use crate::{
    RECORDS, Store, copies, decode, encode,
    generations::{self, RootLease},
    media_generations::{Enablement, LifecycleTiming, flush_copy, prefix_digest, raw_hash},
    restoration_control::{self as control, ExposureBarrier},
    storage,
};
use nw_domain::{DomainError, Result, maintenance::media_lifecycle::GenerationRestorationRecord};
use nw_platform::{files, generation_restoration::QualifiedDirectory, security};
use redb::{ReadableDatabase, ReadableTable};
use tokio_util::sync::CancellationToken;

impl Store {
    pub(super) fn prepare_restoration_authority(
        &self,
        lease: &RootLease,
        record: &GenerationRestorationRecord,
        operation: &Enablement,
    ) -> Result<Authority> {
        let mut timing = LifecycleTiming::start("Validate retained restoration workspace");
        let workspace = copies::workspace(lease, &record.id)?;
        let authority_filename = authority_name(record.plan.kind);
        let authority_path = workspace.join(authority_filename);
        if authority_path.try_exists().map_err(storage)? {
            let authority: Authority = decode(&security::read_private(&authority_path, 65536)?)?;
            verify_authority(lease, &authority)?;
            if encode(&authority.record)? != encode(record)? {
                return Err(refused("Retained restoration acceptance differs"));
            }
            return Ok(authority);
        }
        let source = operation.source_path(lease)?;
        self.db.retain_existing_lock(&source)?;
        let history = generations::activations(lease.root())?;
        if prefix_digest(&history) != record.plan.history_sha256 {
            return Err(refused(
                "Accepted activation history changed before archival",
            ));
        }
        timing.advance("Copy restoration source preimage");
        let source_copy = copies::copy_locked(
            lease,
            &record.id,
            "rollback",
            &source,
            &CancellationToken::new(),
        )?;
        timing.advance("Copy restoration promoted archive");
        let promoted_copy = copies::copy_locked(
            lease,
            &record.id,
            "target",
            &self.generation_path()?,
            &CancellationToken::new(),
        )?;
        timing.advance("Copy restoration overlay workspace");
        copies::copy_locked(
            lease,
            &record.id,
            "restoration",
            &source,
            &CancellationToken::new(),
        )?;
        timing.advance("Flush independent restoration copies");
        flush_copy(&source_copy.path)?;
        flush_copy(&promoted_copy.path)?;
        flush_copy(&workspace.join("restoration"))?;
        timing.advance("Validate archived receipts and build exposure barrier");
        let baseline = operation_path(lease, &operation.id)?.join("rollback");
        let baseline_facts = verify_copy(&baseline)?;
        let source_db = open_closed(&source_copy.path)?;
        let promoted_db = open_closed(&promoted_copy.path)?;
        let baseline_db = open_closed(&baseline)?;
        let source_read = source_db.begin_read().map_err(storage)?;
        let promoted_read = promoted_db.begin_read().map_err(storage)?;
        let baseline_read = baseline_db.begin_read().map_err(storage)?;
        let source_table = source_read.open_table(RECORDS).map_err(storage)?;
        let promoted_table = promoted_read.open_table(RECORDS).map_err(storage)?;
        let baseline_table = baseline_read.open_table(RECORDS).map_err(storage)?;
        control::validate_prestate(
            &baseline_table,
            &source_table,
            &promoted_table,
            operation,
            Some(record),
        )?;
        let accepted = control::receipt(
            &promoted_table,
            &record.receipt_key,
            &record.request_digest,
            &record.id,
            "restoration_id",
        )?;
        let barrier = ExposureBarrier {
            schema_version: 1,
            restoration_id: record.id.clone(),
            enablement_id: operation.id.clone(),
            root_id: self.root_id().into(),
            source_object: files::source_object(&source.join("store.redb"))?,
            source_operation_id: operation.source_operation_id.clone(),
            source_activation_id: operation.source_activation_id.clone(),
            source_revision: operation.source_revision.clone(),
            source_preimage_sha256: source_copy.facts.records_sha256.clone(),
            promoted_archive_sha256: promoted_copy.facts.records_sha256.clone(),
            baseline_sha256: baseline_facts.records_sha256,
            accepted_receipt_sha256: nw_domain::projects::hash(&accepted),
            history_sha256: record.plan.history_sha256.clone(),
            prefix_sha256: record.plan.prefix_sha256.clone(),
            input_delta_sha256: control::delta_digest(
                &source_table,
                &promoted_table,
                &baseline_table,
                record,
            )?,
            predecessor_restoration: operation.predecessor_restoration.clone(),
        };
        let history_directory = security::private_directory(&workspace.join("history"))?;
        timing.advance("Archive and flush activation history");
        let held_archive = QualifiedDirectory::open(&history_directory)?;
        let mut archived = Vec::with_capacity(history.len());
        for (activation, sha256) in history {
            let name = format!("{:010}.json", activation.sequence);
            let raw =
                security::read_private(&lease.state().join("activations").join(&name), 65536)?;
            if nw_domain::projects::hash(&raw) != sha256 {
                return Err(refused(
                    "Active history changed during independent archival",
                ));
            }
            let destination = history_directory.join(&name);
            if destination.try_exists().map_err(storage)? {
                if security::read_private(&destination, 65536)? != raw {
                    return Err(refused("Existing archived history differs"));
                }
            } else {
                security::write_private(&destination, &raw, false)?;
            }
            held_archive.flush_final_file(
                &name,
                &files::source_object(&destination)?,
                &sha256,
                65536,
            )?;
            archived.push(ArchivedActivation {
                name,
                sha256,
                activation,
            });
        }
        let source_location = archived
            .get(record.plan.prefix_count.saturating_sub(1) as usize)
            .ok_or_else(|| refused("Nonempty source prefix is missing"))?
            .activation
            .location
            .clone();
        let authority = Authority {
            schema_version: record.plan.schema_version,
            record: record.clone(),
            operation: operation.clone(),
            source_location,
            source_prestate: source_copy.facts,
            promoted_archive: promoted_copy.facts,
            barrier,
            history: archived,
        };
        timing.advance("Publish and verify restoration authority");
        write_fact(&workspace, authority_filename, &authority)?;
        verify_authority(lease, &authority)?;
        Ok(authority)
    }
    pub(super) fn install_restoration_overlay(
        &self,
        lease: &RootLease,
        authority: &Authority,
    ) -> Result<()> {
        let mut timing =
            LifecycleTiming::start("Verify authority and open immutable restoration inputs");
        verify_authority(lease, authority)?;
        let workspace = operation_path(lease, &authority.record.id)?;
        let source = generations::location_path(lease.root(), &authority.source_location)?;
        let baseline_db =
            open_closed(&operation_path(lease, &authority.operation.id)?.join("rollback"))?;
        let promoted_db = open_closed(&workspace.join("target"))?;
        let baseline_read = baseline_db.begin_read().map_err(storage)?;
        let promoted_read = promoted_db.begin_read().map_err(storage)?;
        let baseline = baseline_read.open_table(RECORDS).map_err(storage)?;
        let promoted = promoted_read.open_table(RECORDS).map_err(storage)?;
        let preimage_db = open_closed(&workspace.join("rollback"))?;
        let preimage_read = preimage_db.begin_read().map_err(storage)?;
        let preimage = preimage_read.open_table(RECORDS).map_err(storage)?;
        // B on S is authoritative. A missing external completion or reappearing F
        // cannot authorize copying, applying the overlay again, or resetting clocks.
        timing.advance("Validate original source before writable repair");
        let repaired = self.open_restoration_control(
            lease,
            &source,
            &authority.barrier.source_object,
            authority,
        )?;
        drop(repaired);
        let live = open_closed(&source)?;
        let armed = control::has_barrier(&live, &authority.record.id)?;
        drop(live);
        if let Some(barrier) = armed {
            if encode(&barrier)? != encode(&authority.barrier)? {
                return Err(refused("Exposure barrier contradicts accepted lineage"));
            }
            return validate_continuity(lease, authority);
        }
        for path in [workspace.join("restoration"), source.clone()] {
            timing.advance("Validate restoration candidate before writable repair");
            let identity = files::source_object(&path.join("store.redb"))?;
            if path == source && identity != authority.barrier.source_object {
                return Err(refused("Original source file identity changed"));
            }
            let database = self.open_restoration_control(lease, &path, &identity, authority)?;
            let existing = {
                let read = database.begin_read().map_err(storage)?;
                let table = read.open_table(RECORDS).map_err(storage)?;
                table
                    .get(format!("restoration-control/{}", authority.record.id).as_str())
                    .map_err(storage)?
                    .map(|row| decode::<ExposureBarrier>(row.value()))
                    .transpose()?
            };
            if let Some(existing) = existing {
                if encode(&existing)? != encode(&authority.barrier)? {
                    return Err(refused("Existing overlay barrier differs"));
                }
                let read = database.begin_read().map_err(storage)?;
                control::validate_continuity(
                    &preimage,
                    &read.open_table(RECORDS).map_err(storage)?,
                    &promoted,
                    &baseline,
                    &authority.operation,
                    &authority.record,
                    &authority.barrier,
                )?;
                drop(read);
                drop(database);
                continue;
            }
            timing.advance("Commit exact restoration overlay and barrier");
            let result = control::install(
                &database,
                &baseline,
                &promoted,
                &authority.operation,
                &authority.record,
                &authority.barrier,
            );
            drop(database);
            timing.advance("Classify restoration commit from retained source facts");
            // A commit error can mean all or none. Never infer rollback from Err.
            let repaired = self.open_restoration_control(lease, &path, &identity, authority)?;
            drop(repaired);
            let observed = open_closed(&path)?;
            let barrier = control::has_barrier(&observed, &authority.record.id)?;
            if let Some(barrier) = barrier {
                if encode(&barrier)? != encode(&authority.barrier)? {
                    return Err(refused("Uncertain commit produced contradictory B"));
                }
                let read = observed.begin_read().map_err(storage)?;
                control::validate_continuity(
                    &preimage,
                    &read.open_table(RECORDS).map_err(storage)?,
                    &promoted,
                    &baseline,
                    &authority.operation,
                    &authority.record,
                    &authority.barrier,
                )?;
            } else {
                let read = observed.begin_read().map_err(storage)?;
                if raw_hash(&read.open_table(RECORDS).map_err(storage)?)?.1
                    != authority.source_prestate.records_sha256
                {
                    return Err(refused(
                        "Uncertain commit has neither complete B nor exact prestate",
                    ));
                }
                let selection = lease.selection()?;
                if selection.activation_id.as_deref()
                    != Some(authority.record.plan.fenced_activation_id.as_str())
                {
                    return Err(refused(
                        "Absent B cannot be retried after the fence is no longer selected",
                    ));
                }
                return result.and(Err(refused(
                    "B is absent; accepted recovery may retry only while F remains fenced",
                )));
            }
        }
        timing.advance("Validate final original source continuity");
        validate_continuity(lease, authority)
    }
    pub(super) fn validate_migration_records_for_media(&self) -> Result<()> {
        self.visit_executions(|job| {
            if !job.terminal() {
                return Err(DomainError::new(
                    "OWNER_BUSY",
                    "Accepted work must drain before restoration",
                ));
            }
            Ok(())
        })?;
        self.visit::<serde_json::Value>("upload/", |raw| {
            if matches!(
                raw.get("phase").and_then(serde_json::Value::as_str),
                Some("receiving" | "reserved")
            ) {
                return Err(DomainError::new(
                    "OWNER_BUSY",
                    "Intake must drain before restoration",
                ));
            }
            Ok(())
        })
    }
}
