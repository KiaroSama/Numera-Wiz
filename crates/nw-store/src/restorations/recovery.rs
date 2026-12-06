//! Recover exposure of the accepted activation prefix and retain its observation.
use super::evidence::write_fact;
use super::{
    Authority, authority_name, open_closed, operation_path, refused, validate_continuity,
    verify_authority,
};
use crate::{
    RECORDS, Store,
    control_backend::{self, SourceInspection},
    decode, encode,
    generations::{self, Activation, RootLease},
    media_generations::LifecycleTiming,
    restoration_control::{self as control, ExposureBarrier},
    storage, versions,
};
use nw_domain::{
    Result,
    maintenance::media_lifecycle::{GenerationPromotionRecord, MediaInitializationRecord},
};
use nw_platform::{files, generation_restoration::QualifiedDirectory, security};
use redb::{ReadableDatabase, ReadableTable};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

pub(crate) fn expose_prefix(lease: &RootLease, authority: &Authority) -> Result<()> {
    let _activation = lease.lock_activation_mutation()?;
    let _timing = LifecycleTiming::start("Verify and remove owned suffix with fence last");
    verify_authority(lease, authority)?;
    validate_continuity(lease, authority)?;
    observe_installed_source(lease, authority)?;
    let directory = lease.state().join("activations");
    let held = QualifiedDirectory::open(&directory)?;
    let mut seen = std::collections::BTreeSet::new();
    for (count, entry) in std::fs::read_dir(&directory).map_err(storage)?.enumerate() {
        let entry = entry.map_err(storage)?;
        if count >= 256 {
            return Err(refused("Activation directory exceeds256 entries"));
        }
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| refused("Unknown activation name encoding"))?;
        if name.starts_with(".credential-") {
            continue;
        }
        let archived = authority
            .history
            .iter()
            .find(|item| item.name == name)
            .ok_or_else(|| refused("Unowned activation suffix member was preserved"))?;
        let raw = security::read_private(&entry.path(), 65536)?;
        if nw_domain::projects::hash(&raw) != archived.sha256 {
            return Err(refused("Active suffix differs from independent archive"));
        }
        seen.insert(name);
    }
    let prefix = authority.record.plan.prefix_count as usize;
    if authority.history[..prefix]
        .iter()
        .any(|entry| !seen.contains(&entry.name))
    {
        return Err(refused(
            "Original nonempty compatible prefix is missing; no fallback is allowed",
        ));
    }
    for entry in authority.history[prefix..].iter().rev() {
        if !seen.contains(&entry.name) {
            continue;
        }
        if entry.activation.sequence == authority.record.plan.prefix_count + 1 {
            validate_continuity(lease, authority)?;
        }
        let identity = files::source_object(&directory.join(&entry.name))?;
        held.remove_activation(&entry.name, &identity, &entry.sha256)?;
    }
    held.flush_activation_removals()?;
    let selected = lease.selection()?;
    if selected.activation_id.as_deref()
        != Some(authority.record.plan.source_activation_id.as_str())
    {
        return Err(refused(
            "Restoration did not expose the exact original compatible selection",
        ));
    }
    Ok(())
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct InstalledObservation {
    schema_version: u32,
    restoration_id: String,
    root_id: String,
    authority_sha256: String,
    barrier_sha256: String,
    source_object: nw_domain::records::NativeObjectIdentity,
    records_sha256: String,
    record_count: u32,
    file_sha256: String,
    file_bytes: String,
    observation: String,
}
fn observe_installed_source(lease: &RootLease, authority: &Authority) -> Result<()> {
    let directory = operation_path(lease, &authority.record.id)?;
    const INSTALLED: &str = "restoration-installed.json";
    let path = directory.join(INSTALLED);
    let authority_sha256 = nw_domain::projects::hash(&encode(authority)?);
    let barrier_sha256 = nw_domain::projects::hash(&encode(&authority.barrier)?);
    if path.try_exists().map_err(storage)? {
        let stamp = files::SourceStamp::capture_resolved(&path)?;
        let raw = security::read_private(&path, 65536)?;
        let observed: InstalledObservation = decode(&raw)?;
        if observed.schema_version != 1
            || observed.restoration_id != authority.record.id
            || observed.root_id != authority.record.plan.root_id
            || observed.authority_sha256 != authority_sha256
            || observed.barrier_sha256 != barrier_sha256
            || observed.source_object != authority.barrier.source_object
            || observed.record_count > versions::MAX_GENERATION_RECORDS
            || observed.observation != "closed_source_with_verified_B_point_in_time_only"
            || !(1..=versions::MAX_GENERATION_BYTES)
                .contains(&nw_domain::media_execution::exact(&observed.file_bytes)?)
        {
            return Err(refused("Retained installed observation binding differs"));
        }
        nw_domain::media_execution::hash(&observed.records_sha256)?;
        nw_domain::media_execution::hash(&observed.file_sha256)?;
        // Old work may legitimately change all physical/raw facts after exposure.
        // Retry durability with the accepted observation's exact retained bytes.
        return QualifiedDirectory::open(&directory)?.flush_final_file(
            INSTALLED,
            &stamp.object_identity()?,
            &nw_domain::projects::hash(&raw),
            65536,
        );
    }
    validate_continuity(lease, authority)?;
    let source = generations::location_path(lease.root(), &authority.source_location)?;
    let file = source.join("store.redb");
    let stamp = files::SourceStamp::capture_resolved(&file)?;
    let facts = versions::inspect_closed(&source)?;
    let physical = files::identity(&file, &CancellationToken::new())?;
    let source_object = files::source_object(&file)?;
    stamp.revalidate()?;
    if source_object != authority.barrier.source_object || physical.bytes != facts.store_bytes {
        return Err(refused(
            "Installed observation source changed during capture",
        ));
    }
    write_fact(
        &directory,
        INSTALLED,
        &InstalledObservation {
            schema_version: 1,
            restoration_id: authority.record.id.clone(),
            root_id: facts.root_id,
            authority_sha256,
            barrier_sha256,
            source_object,
            records_sha256: facts.records_sha256,
            record_count: facts.record_count,
            file_sha256: physical.sha256,
            file_bytes: physical.bytes,
            observation: "closed_source_with_verified_B_point_in_time_only".into(),
        },
    )
}
pub(crate) fn complete_observation(lease: &RootLease, authority: &Authority) -> Result<()> {
    observe_installed_source(lease, authority)?;
    write_fact(
        &operation_path(lease, &authority.record.id)?,
        "restoration-complete.json",
        &serde_json::json!({
            "schema_version":1,"restoration_id":authority.record.id,
            "barrier_sha256":nw_domain::projects::hash(&encode(&authority.barrier)?),
            "source_activation_id":authority.record.plan.source_activation_id,
            "completion":"compatible_prefix_observed_after_owned_removal",
            "durability":"documented_local_file_flush; process_crash_recovery; no_universal_power_loss_claim"
        }),
    )
}
/// Runs under the stable root lock before normal activation parsing. Only an
/// independently archived genuine acceptance plus B can authorize suffix repair.
pub(crate) fn repair_owned_suffix(lease: &RootLease) -> Result<()> {
    let parent = lease.state().join("generation-workspaces");
    if !parent.try_exists().map_err(storage)? {
        return Ok(());
    }
    let mut nodes = Vec::new();
    for (count, member) in std::fs::read_dir(&parent).map_err(storage)?.enumerate() {
        let member = member.map_err(storage)?;
        if count >= 16 {
            return Err(refused("Accepted lineage exceeds16 retained workspaces"));
        }
        for name in [
            "restoration-authority.json",
            "mixed-restoration-authority.json",
        ] {
            let path = member.path().join(name);
            if !path.try_exists().map_err(storage)? {
                continue;
            }
            let authority: Authority = decode(&security::read_private(&path, 65536)?)?;
            if member.file_name().to_str() != Some(authority.record.id.as_str())
                || authority_name(authority.record.plan.kind) != name
                || nodes
                    .iter()
                    .any(|node: &Authority| node.record.id == authority.record.id)
            {
                return Err(refused("Accepted restoration workspace identity differs"));
            }
            verify_authority(lease, &authority)?;
            nodes.push(authority);
        }
    }
    if nodes.is_empty() {
        return Ok(());
    }
    let mut predecessors = std::collections::BTreeSet::new();
    for node in &nodes {
        if let Some(previous) = &node.operation.predecessor_restoration
            && (!nodes
                .iter()
                .any(|candidate| candidate.record.id == *previous)
                || !predecessors.insert(previous.clone()))
        {
            return Err(refused(
                "Accepted restoration successor lineage is missing or branches",
            ));
        }
    }
    let leaves: Vec<_> = nodes
        .iter()
        .filter(|node| !predecessors.contains(&node.record.id))
        .collect();
    if leaves.len() != 1 {
        return Err(refused(
            "Accepted restoration lineage has no unique successor",
        ));
    }
    let authority = leaves[0];
    let mut visited = std::collections::BTreeSet::new();
    let mut next = Some(authority.record.id.as_str());
    while let Some(id) = next {
        if !visited.insert(id) {
            return Err(refused("Accepted restoration lineage is cyclic"));
        }
        let node = nodes
            .iter()
            .find(|node| node.record.id == id)
            .ok_or_else(|| refused("Accepted restoration predecessor is missing"))?;
        next = node.operation.predecessor_restoration.as_deref();
    }
    if visited.len() != nodes.len() {
        return Err(refused("Accepted restoration lineage is disconnected"));
    }
    // A later accepted enablement explicitly binds the terminal restoration. Old
    // nodes must not capture its newly fenced source or newly published activation.
    let source = generations::location_path(lease.root(), &authority.source_location)?;
    let selected = generations::activations(lease.root())
        .ok()
        .and_then(|mut history| history.pop());
    let inspection = if let Some((selected, _)) = selected {
        let path = generations::location_path(lease.root(), &selected.location)?;
        // Inspect possible successors without granting their original database writes.
        let inspected = SourceInspection::capture(&path, None)?;
        let (root_id, snapshot) = inspected.observed();
        if accepted_successor(authority, &selected, root_id, snapshot)? {
            inspected.revalidate()?;
            return Ok(());
        }
        // Repair may reuse this bounded probe only for the same selected original.
        (path == source).then_some(inspected)
    } else {
        None
    };
    control_backend::repair_accepted_source(lease, &source, authority, inspection)?;
    let database = open_closed(&source)?;
    let barrier = control::has_barrier(&database, &authority.record.id)?;
    drop(database);
    if let Some(barrier) = barrier {
        if encode(&barrier)? != encode(&authority.barrier)? {
            return Err(refused("Preselection B contradicts accepted lineage"));
        }
        validate_continuity(lease, authority)?;
        expose_prefix(lease, authority)?;
        complete_observation(lease, authority)?;
    } else {
        // Without B no deletion is authorized. Strict history must still contain F.
        let history = generations::activations(lease.root())?;
        if history
            .get(authority.record.plan.prefix_count as usize)
            .is_none_or(|(entry, _)| entry.id != authority.record.plan.fenced_activation_id)
        {
            return Err(refused(
                "Absent B cannot authorize a missing or partial incompatible fence",
            ));
        }
    }
    Ok(())
}
fn accepted_successor(
    authority: &Authority,
    selected: &Activation,
    root_id: &str,
    snapshot: &std::path::Path,
) -> Result<bool> {
    if root_id != authority.record.plan.root_id {
        return Err(refused("Successor root identity differs"));
    }
    let database = open_closed(snapshot)?;
    let read = database.begin_read().map_err(storage)?;
    let table = read.open_table(RECORDS).map_err(storage)?;
    for (prefix, pending, field) in [
        (
            "generation-promotion",
            "meta/pending-promotion",
            "promotion_id",
        ),
        (
            "generation-initialization",
            "meta/pending-initialization",
            "initialization_id",
        ),
        (
            "generation-media-v2",
            crate::media_generations_v2::PENDING_MIXED_ENABLEMENT,
            "enablement_id",
        ),
    ] {
        let pending_id = table
            .get(pending)
            .map_err(storage)?
            .map(|row| String::from_utf8(row.value().to_vec()).map_err(storage))
            .transpose()?;
        let candidate = pending_id.as_deref().unwrap_or(&selected.operation_id);
        if candidate == authority.operation.id
            || (pending_id.is_none() && candidate == authority.operation.source_operation_id)
        {
            continue;
        }
        let Some(row) = table
            .get(format!("{prefix}/{candidate}").as_str())
            .map_err(storage)?
        else {
            continue;
        };
        let (id, predecessor, root, receipt_key, request_digest) =
            if prefix == "generation-promotion" {
                let record: GenerationPromotionRecord = decode(row.value())?;
                record.plan.validate_hash()?;
                if record.schema_version != 1 || record.id != record.plan.id {
                    return Err(refused("Successor promotion identity differs"));
                }
                (
                    record.id,
                    record.predecessor_restoration,
                    record.plan.root_id,
                    record.receipt_key,
                    record.request_digest,
                )
            } else if prefix == "generation-initialization" {
                let record: MediaInitializationRecord = decode(row.value())?;
                record.plan.validate_hash()?;
                if record.schema_version != 1 || record.id != record.plan.id {
                    return Err(refused("Successor initialization identity differs"));
                }
                (
                    record.id,
                    record.predecessor_restoration,
                    record.plan.root_id,
                    record.receipt_key,
                    record.request_digest,
                )
            } else {
                let record: crate::media_generations_v2::RecordV2 = decode(row.value())?;
                record.validate(candidate, root_id)?;
                let operation = record.operation();
                (
                    operation.id,
                    operation.predecessor_restoration,
                    operation.root_id,
                    operation.receipt_key,
                    operation.request_digest,
                )
            };
        if id != candidate
            || predecessor.as_deref() != Some(authority.record.id.as_str())
            || root != authority.record.plan.root_id
        {
            return Err(refused(
                "A later generation lacks the required accepted predecessor binding",
            ));
        }
        control::receipt(&table, &receipt_key, &request_digest, candidate, field)?;
        return Ok(true);
    }
    Ok(false)
}
impl Store {
    pub(crate) fn terminal_restoration_predecessor(&self) -> Result<Option<String>> {
        let mut nodes = Vec::new();
        self.visit::<ExposureBarrier>("restoration-control/", |barrier| {
            if barrier.schema_version != 1 || barrier.root_id != self.root_id() {
                return Err(refused("Retained exposure lineage identity differs"));
            }
            nw_domain::projects::validate_id(&barrier.restoration_id)?;
            nodes.push(barrier);
            if nodes.len() > 16 {
                return Err(refused("Retained exposure lineage exceeds16 operations"));
            }
            Ok(())
        })?;
        let predecessors: std::collections::BTreeSet<_> = nodes
            .iter()
            .filter_map(|node| node.predecessor_restoration.as_ref())
            .collect();
        let leaves: Vec<_> = nodes
            .iter()
            .filter(|node| !predecessors.contains(&node.restoration_id))
            .collect();
        match leaves.as_slice() {
            [] if nodes.is_empty() => Ok(None),
            [leaf] => {
                let mut visited = std::collections::BTreeSet::new();
                let mut next = Some(leaf.restoration_id.as_str());
                while let Some(id) = next {
                    if !visited.insert(id) {
                        return Err(refused("Retained restoration lineage is cyclic"));
                    }
                    let node = nodes
                        .iter()
                        .find(|node| node.restoration_id == id)
                        .ok_or_else(|| refused("Retained restoration predecessor is missing"))?;
                    next = node.predecessor_restoration.as_deref();
                }
                if visited.len() != nodes.len() {
                    return Err(refused(
                        "Retained restoration lineage contains a disconnected branch",
                    ));
                }
                Ok(Some(leaf.restoration_id.clone()))
            }
            _ => Err(refused(
                "Retained source lineage does not have one terminal predecessor",
            )),
        }
    }
}
