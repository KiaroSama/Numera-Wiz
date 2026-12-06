//! Read and validate the durable restoration authority and its source facts.
use super::{Authority, open_closed, operation_path, refused, verify_copy};
use crate::{
    RECORDS, decode, encode,
    generations::{self, Activation, RootLease},
    media_generations::{Enablement, LifecycleTiming, prefix_digest, raw_hash},
    restoration_control as control, storage,
};
use nw_domain::{
    Result,
    maintenance::media_lifecycle::{
        EnablementPhase, GenerationPromotionRecord, MediaInitializationRecord,
    },
};
use nw_platform::{files, generation_restoration::QualifiedDirectory, security};
use redb::{ReadableDatabase, ReadableTable};
use serde::Serialize;
use std::path::Path;

pub(super) fn write_fact(directory: &Path, name: &str, value: &impl Serialize) -> Result<()> {
    let raw = encode(value)?;
    if raw.len() > 65536 {
        return Err(refused("Restoration proof exceeds64KiB"));
    }
    let path = directory.join(name);
    if path.try_exists().map_err(storage)? {
        if security::read_private(&path, 65536)? != raw {
            return Err(refused("Immutable restoration proof differs"));
        }
    } else {
        security::write_private(&path, &raw, false)?;
    }
    QualifiedDirectory::open(directory)?.flush_final_file(
        name,
        &files::source_object(&path)?,
        &nw_domain::projects::hash(&raw),
        65536,
    )
}
pub(crate) fn verify_authority(lease: &RootLease, authority: &Authority) -> Result<()> {
    let _timing =
        LifecycleTiming::start("Verify genuine restoration authority and immutable archives");
    authority.record.plan.validate_hash()?;
    let record = &authority.record;
    let plan = &record.plan;
    let prefix = plan.prefix_count as usize;
    if authority.schema_version != plan.schema_version
        || record.schema_version != plan.schema_version
        || record.id != plan.id
        || authority.operation.id != plan.enablement_id
        || authority.operation.restoration_kind() != plan.kind
        || authority.operation.root_id != plan.root_id
        || authority.history.len() != plan.history_count as usize
        || prefix == 0
        || prefix >= authority.history.len()
        || authority.history[prefix].activation.id != plan.fenced_activation_id
        || authority.history[prefix - 1].activation.id != plan.source_activation_id
        || authority.history[prefix - 1].activation.location != authority.source_location
    {
        return Err(refused("Accepted restoration lineage is inconsistent"));
    }
    let workspace = operation_path(lease, &record.id)?;
    if verify_copy(&workspace.join("rollback"))? != authority.source_prestate
        || verify_copy(&workspace.join("target"))? != authority.promoted_archive
    {
        return Err(refused("Restoration retained input facts differ"));
    }
    let promoted_db = open_closed(&workspace.join("target"))?;
    let read = promoted_db.begin_read().map_err(storage)?;
    let table = read.open_table(RECORDS).map_err(storage)?;
    let row = table
        .get(format!("generation-restoration/{}", record.id).as_str())
        .map_err(storage)?
        .ok_or_else(|| refused("Archived accepted restoration journal is missing"))?;
    if row.value() != encode(record)? {
        return Err(refused("Archived acceptance journal differs"));
    }
    let receipt = control::receipt(
        &table,
        &record.receipt_key,
        &record.request_digest,
        &record.id,
        "restoration_id",
    )?;
    if nw_domain::projects::hash(&receipt) != authority.barrier.accepted_receipt_sha256 {
        return Err(refused("Archived genuine receipt differs"));
    }
    let source_db = open_closed(&workspace.join("rollback"))?;
    let source_read = source_db.begin_read().map_err(storage)?;
    let source = source_read.open_table(RECORDS).map_err(storage)?;
    let baseline_path = operation_path(lease, &authority.operation.id)?.join("rollback");
    let baseline_facts = verify_copy(&baseline_path)?;
    let baseline_db = open_closed(&baseline_path)?;
    let baseline_read = baseline_db.begin_read().map_err(storage)?;
    let baseline = baseline_read.open_table(RECORDS).map_err(storage)?;
    let operation = &authority.operation;
    verify_enablement_journal(&source, operation)?;
    control::validate_prestate(&baseline, &source, &table, operation, Some(record))?;
    let barrier = &authority.barrier;
    let source_path = generations::location_path(lease.root(), &authority.source_location)?;
    if barrier.schema_version != 1
        || barrier.restoration_id != record.id
        || barrier.enablement_id != operation.id
        || barrier.root_id != plan.root_id
        || barrier.source_operation_id != operation.source_operation_id
        || barrier.source_activation_id != operation.source_activation_id
        || barrier.source_revision != operation.source_revision
        || barrier.source_preimage_sha256 != authority.source_prestate.records_sha256
        || authority.source_prestate.records_sha256 != plan.source_records_sha256
        || barrier.promoted_archive_sha256 != authority.promoted_archive.records_sha256
        || barrier.baseline_sha256 != baseline_facts.records_sha256
        || baseline_facts.records_sha256 != operation.source_records_sha256
        || baseline_facts.record_count != operation.source_records
        || barrier.history_sha256 != plan.history_sha256
        || barrier.prefix_sha256 != plan.prefix_sha256
        || barrier.predecessor_restoration != operation.predecessor_restoration
        || barrier.source_object != files::source_object(&source_path.join("store.redb"))?
        || barrier.input_delta_sha256 != control::delta_digest(&source, &table, &baseline, record)?
    {
        return Err(refused(
            "Exposure barrier does not match independently accepted archive facts",
        ));
    }
    let mut history = Vec::with_capacity(authority.history.len());
    for (index, entry) in authority.history.iter().enumerate() {
        let raw = security::read_private(&workspace.join("history").join(&entry.name), 65536)?;
        if entry.name != format!("{:010}.json", index + 1)
            || entry.activation.sequence as usize != index + 1
            || nw_domain::projects::hash(&raw) != entry.sha256
            || serde_json::to_value(decode::<Activation>(&raw)?).map_err(storage)?
                != serde_json::to_value(&entry.activation).map_err(storage)?
            || entry.activation.root_id != plan.root_id
        {
            return Err(refused("Independent archived activation bytes differ"));
        }
        history.push((entry.activation.clone(), entry.sha256.clone()));
    }
    if prefix_digest(&history) != plan.history_sha256
        || prefix_digest(&history[..prefix]) != plan.prefix_sha256
    {
        return Err(refused("Archived history/prefix commitment differs"));
    }
    Ok(())
}
pub(crate) fn validate_source_snapshot(
    lease: &RootLease,
    authority: &Authority,
    snapshot: &Path,
) -> Result<()> {
    verify_authority(lease, authority)?;
    let current_db = open_closed(snapshot)?;
    let current_read = current_db.begin_read().map_err(storage)?;
    let current = current_read.open_table(RECORDS).map_err(storage)?;
    let workspace = operation_path(lease, &authority.record.id)?;
    let preimage_db = open_closed(&workspace.join("rollback"))?;
    let promoted_db = open_closed(&workspace.join("target"))?;
    let baseline_db =
        open_closed(&operation_path(lease, &authority.operation.id)?.join("rollback"))?;
    let preimage_read = preimage_db.begin_read().map_err(storage)?;
    let promoted_read = promoted_db.begin_read().map_err(storage)?;
    let baseline_read = baseline_db.begin_read().map_err(storage)?;
    let promoted = promoted_read.open_table(RECORDS).map_err(storage)?;
    let baseline = baseline_read.open_table(RECORDS).map_err(storage)?;
    if let Some(barrier) = control::has_barrier(&current_db, &authority.record.id)? {
        if encode(&barrier)? != encode(&authority.barrier)? {
            return Err(refused(
                "Source exposure barrier contradicts accepted lineage",
            ));
        }
        control::validate_continuity(
            &preimage_read.open_table(RECORDS).map_err(storage)?,
            &current,
            &promoted,
            &baseline,
            &authority.operation,
            &authority.record,
            &authority.barrier,
        )
    } else {
        if raw_hash(&current)?
            != (
                authority.source_prestate.record_count,
                authority.source_prestate.records_sha256.clone(),
            )
        {
            return Err(refused(
                "Unarmed source differs from the exact accepted prestate",
            ));
        }
        let history = generations::activations(lease.root())?;
        if history
            .last()
            .is_none_or(|(entry, _)| entry.id != authority.record.plan.fenced_activation_id)
            || prefix_digest(&history) != authority.record.plan.history_sha256
        {
            return Err(refused(
                "Absent B requires the complete original history with F still selected",
            ));
        }
        control::validate_prestate(
            &baseline,
            &current,
            &promoted,
            &authority.operation,
            Some(&authority.record),
        )
    }
}
pub(crate) fn validate_continuity(lease: &RootLease, authority: &Authority) -> Result<()> {
    let _timing =
        LifecycleTiming::start("Validate current source barrier and old business continuity");
    let source = generations::location_path(lease.root(), &authority.source_location)?;
    if files::source_object(&source.join("store.redb"))? != authority.barrier.source_object {
        return Err(refused(
            "Armed source native identity changed; physical rewind is forbidden",
        ));
    }
    let database = open_closed(&source)?;
    let installed = control::has_barrier(&database, &authority.record.id)?
        .ok_or_else(|| refused("Complete source exposure barrier is absent"))?;
    if encode(&installed)? != encode(&authority.barrier)? {
        return Err(refused("Source B contradicts accepted restoration"));
    }
    let current_read = database.begin_read().map_err(storage)?;
    let current = current_read.open_table(RECORDS).map_err(storage)?;
    let workspace = operation_path(lease, &authority.record.id)?;
    let preimage_db = open_closed(&workspace.join("rollback"))?;
    let promoted_db = open_closed(&workspace.join("target"))?;
    let baseline_db =
        open_closed(&operation_path(lease, &authority.operation.id)?.join("rollback"))?;
    let preimage_read = preimage_db.begin_read().map_err(storage)?;
    let promoted_read = promoted_db.begin_read().map_err(storage)?;
    let baseline_read = baseline_db.begin_read().map_err(storage)?;
    control::validate_continuity(
        &preimage_read.open_table(RECORDS).map_err(storage)?,
        &current,
        &promoted_read.open_table(RECORDS).map_err(storage)?,
        &baseline_read.open_table(RECORDS).map_err(storage)?,
        &authority.operation,
        &authority.record,
        &authority.barrier,
    )
}

fn verify_enablement_journal(
    source: &impl ReadableTable<&'static str, &'static [u8]>,
    expected: &Enablement,
) -> Result<()> {
    let key = expected.record_key();
    let raw = source
        .get(key.as_str())
        .map_err(storage)?
        .ok_or_else(|| refused("Accepted enablement journal missing"))?;
    let actual = if expected.mixed_media {
        let record: crate::media_generations_v2::RecordV2 = decode(raw.value())?;
        record.validate(&expected.id, &expected.root_id)?;
        record.operation()
    } else if expected.initialization {
        let record: MediaInitializationRecord = decode(raw.value())?;
        record.plan.validate_hash()?;
        let plan = record.plan;
        Enablement {
            id: record.id,
            initialization: true,
            mixed_media: false,
            root_id: plan.root_id,
            receipt_key: record.receipt_key,
            request_digest: record.request_digest,
            source_generation: plan.source_generation,
            source_activation_id: plan.source_activation_id,
            source_operation_id: plan.source_operation_id,
            source_revision: plan.source_guard_revision,
            source_sequence: plan.source_activation_sequence,
            source_prefix_sha256: plan.source_prefix_sha256,
            source_records_sha256: plan.source_records_sha256,
            source_records: plan.source_records,
            source_bytes: plan.source_bytes,
            source_capabilities: plan.source_capabilities,
            target_generation: plan.target_generation,
            activation_id: record.activation_id,
            phase: record.phase,
            predecessor_restoration: record.predecessor_restoration,
        }
    } else {
        let record: GenerationPromotionRecord = decode(raw.value())?;
        record.plan.validate_hash()?;
        let plan = record.plan;
        Enablement {
            id: record.id,
            initialization: false,
            mixed_media: false,
            root_id: plan.root_id,
            receipt_key: record.receipt_key,
            request_digest: record.request_digest,
            source_generation: plan.source_generation,
            source_activation_id: plan.source_activation_id,
            source_operation_id: plan.source_guard.migration_id,
            source_revision: plan.source_guard.revision,
            source_sequence: plan.source_activation_sequence,
            source_prefix_sha256: plan.source_prefix_sha256,
            source_records_sha256: plan.source_records_sha256,
            source_records: plan.source_records,
            source_bytes: plan.source_bytes,
            source_capabilities: plan.source_capabilities,
            target_generation: plan.target_generation,
            activation_id: record.activation_id,
            phase: record.phase,
            predecessor_restoration: record.predecessor_restoration,
        }
    };
    let mut expected = expected.clone();
    expected.phase = EnablementPhase::Accepted;
    if encode(&actual)? != encode(&expected)? {
        return Err(refused(
            "External authority differs from the original accepted enablement journal",
        ));
    }
    control::receipt(
        source,
        &actual.receipt_key,
        &actual.request_digest,
        &actual.id,
        actual.receipt_field(),
    )?;
    Ok(())
}
