//! Check closed generation bytes, namespace retention and rollback custody.
use super::*;

pub(super) struct Snapshot {
    pub(super) rows: BTreeMap<String, Vec<u8>>,
    pub(super) facts: GenerationFacts,
    pub(super) activation: Option<String>,
}
fn project_key(key: &str) -> bool {
    key.starts_with("project/") || key.starts_with("project-")
}
pub(super) fn legacy_key(key: &str) -> bool {
    ["plan/", "batch-plan/", "receipt/"]
        .iter()
        .any(|prefix| key.starts_with(prefix))
        || key == "profile/compat-legacy"
}
pub(super) fn raw_locked(path: &Path, activation: Option<String>) -> Result<Snapshot> {
    let rows = {
        let database = redb::Database::builder()
            .set_cache_size(8 * 1024 * 1024)
            .open_read_only(path.join("store.redb"))?;
        let transaction = database.begin_read()?;
        let table = transaction.open_table(RECORDS)?;
        let mut rows = BTreeMap::new();
        let mut namespaces = BTreeSet::new();
        let mut bytes = 0usize;
        for row in table.iter()? {
            let (key, value) = row?;
            let key = key.value();
            let value = value.value();
            ensure!(
                key.len() <= 512 && value.len() <= 8 * 1024 * 1024 && rows.len() < 50000,
                "Raw fixture key/record/count bound exceeded"
            );
            bytes = bytes
                .checked_add(key.len())
                .and_then(|sum| sum.checked_add(value.len()))
                .context("Raw fixture bytes")?;
            ensure!(
                bytes <= 32 * 1024 * 1024,
                "Raw fixture exceeds total 32MiB snapshot budget"
            );
            namespaces.insert(key.split('/').next().unwrap_or("").to_owned());
            ensure!(
                namespaces.len() <= 128,
                "Raw fixture namespace bound exceeded"
            );
            rows.insert(key.to_owned(), value.to_vec());
        }
        rows
    };
    let facts = nw_store::versions::inspect_closed(path)?;
    ensure!(
        rows.len() == facts.record_count as usize,
        "Independent raw record counts differ"
    );
    let mut hash = Sha256::new();
    hash.update(b"numera-generation-records-v1\0");
    for (key, value) in &rows {
        hash.update((key.len() as u64).to_le_bytes());
        hash.update(key.as_bytes());
        hash.update((value.len() as u64).to_le_bytes());
        hash.update(value);
    }
    ensure!(
        hex::encode(hash.finalize()) == facts.records_sha256,
        "Independent full raw fingerprints differ"
    );
    ensure!(
        rows.get("meta/root")
            .is_some_and(|root| root == facts.root_id.as_bytes())
            && rows
                .get("meta/signing-key")
                .is_some_and(|key| key.len() == 32),
        "Raw root/replay identity missing"
    );
    Ok(Snapshot {
        rows,
        facts,
        activation,
    })
}
pub(super) fn record_snapshot(
    name: &str,
    snapshot: &Snapshot,
    path: &Path,
    evidence: &Evidence,
) -> Result<()> {
    evidence.record(json!({"phase":"closed-checkpoint","checkpoint":name,"selected_path":path,"activation_id":snapshot.activation,"facts":snapshot.facts,"physical_store":file_identity(&path.join("store.redb"))?,"rows":snapshot.rows.iter().map(|(key,value)|json!({"key":key,"bytes":value.len(),"sha256":sha(value)})).collect::<Vec<_>>() }))
}
pub(super) fn closed(root: &Path, name: &str, evidence: &Evidence) -> Result<Snapshot> {
    let lease = RootLease::acquire(root)?;
    lease
        .with_selected_generation_read(|path, selection| {
            let observed = || -> Result<Snapshot> {
                ensure!(
                    path.starts_with(root),
                    "Selected generation escaped fixture root"
                );
                let snapshot = raw_locked(path, selection.activation_id.clone())?;
                if let Some(version) = selection.store_version {
                    ensure!(
                        snapshot.facts.store_version == version,
                        "Selected raw schema differs from activation"
                    );
                }
                record_snapshot(name, &snapshot, path, evidence)?;
                Ok(snapshot)
            };
            observed().map_err(nw_platform::files::io_error)
        })
        .map_err(anyhow::Error::from)
}
pub(super) fn preserved(
    original: &Snapshot,
    current: &Snapshot,
    include: impl Fn(&str) -> bool,
) -> Result<()> {
    ensure!(
        original.rows["meta/root"] == current.rows["meta/root"]
            && original.rows["meta/signing-key"] == current.rows["meta/signing-key"],
        "Protected raw root/replay identity changed"
    );
    for (key, bytes) in original.rows.iter().filter(|(key, _)| include(key)) {
        ensure!(
            current.rows.get(key) == Some(bytes),
            "A previously acknowledged raw row changed or disappeared: {key}"
        );
    }
    Ok(())
}
pub(super) fn projects_identical(original: &Snapshot, current: &Snapshot) -> Result<()> {
    let old = original
        .rows
        .iter()
        .filter(|(key, _)| project_key(key))
        .collect::<BTreeMap<_, _>>();
    let new = current
        .rows
        .iter()
        .filter(|(key, _)| project_key(key))
        .collect::<BTreeMap<_, _>>();
    ensure!(old == new, "Project key set or exact raw bytes changed");
    preserved(original, current, legacy_key)
}
pub(super) fn guard(snapshot: &Snapshot, migration: &str, revision: &str) -> Result<Vec<u8>> {
    let bytes = snapshot
        .rows
        .get("meta/rollback-guard")
        .context("Adoption guard missing")?;
    let value: Value = serde_json::from_slice(bytes)?;
    ensure!(
        value["schema_version"] == 1
            && value["migration_id"] == migration
            && value["activation_id"].as_str() == snapshot.activation.as_deref()
            && value["revision"] == revision,
        "Actual adoption guard identity/revision differs"
    );
    Ok(bytes.clone())
}
pub(super) struct RollbackProof {
    rows: Snapshot,
    store: Value,
    manifest: Vec<u8>,
    complete: Vec<u8>,
}
pub(super) fn rollback(
    root: &Path,
    plan: &Value,
    original: &Snapshot,
    project: &Snapshot,
    name: &str,
    evidence: &Evidence,
) -> Result<RollbackProof> {
    let migration = text(plan, "id")?;
    ensure!(
        uuid::Uuid::parse_str(&migration)?.to_string() == migration,
        "Migration ID must be canonical UUID"
    );
    let lease = RootLease::acquire(root)?;
    let selection = lease.selection()?;
    ensure!(
        matches!(&selection.location, GenerationLocation::Workspace { operation_id, role: nw_store::generations::GenerationRole::Target } if operation_id == &migration),
        "Activation selected a different migration target"
    );
    let expected = lease
        .state()
        .join("generation-workspaces")
        .join(&migration)
        .join("rollback");
    let path = fs::canonicalize(&expected)?;
    ensure!(
        path == expected && path.starts_with(root),
        "Retained rollback path escaped operation workspace"
    );
    let _lock = RootLock::acquire(&path)?;
    let rows = raw_locked(&path, None)?;
    preserved(original, &rows, legacy_key)?;
    projects_identical(project, &rows)?;
    ensure!(
        rows.facts.store_version == 2
            && plan["source_records_sha256"] == rows.facts.records_sha256
            && Some(rows.facts.record_count as u64) == plan["source_records"].as_u64(),
        "Rollback full raw source differs from prior reviewed preacceptance source"
    );
    let manifest = security::read_private(&path.join("copy.json"), 65536)?;
    let complete = security::read_private(&path.join("complete.json"), 65536)?;
    let manifest_value: Value = serde_json::from_slice(&manifest)?;
    let proof: Value = serde_json::from_slice(&complete)?;
    let store = file_identity(&path.join("store.redb"))?;
    ensure!(
        manifest_value["schema_version"] == 1
            && manifest_value["operation_id"] == migration
            && manifest_value["role"] == "rollback"
            && manifest_value["source"] == serde_json::to_value(&rows.facts)?,
        "Retained rollback manifest facts differ"
    );
    let store_bytes = store["bytes"]
        .as_u64()
        .context("Rollback physical length")?
        .to_string();
    ensure!(
        manifest_value["source_file_sha256"] == store["sha256"]
            && manifest_value["source_file_bytes"] == store_bytes
            && proof["schema_version"] == 1
            && proof["manifest_sha256"] == sha(&manifest)
            && proof["store_sha256"] == store["sha256"]
            && proof["store_bytes"] == store_bytes
            && proof["records_sha256"] == rows.facts.records_sha256,
        "Retained rollback physical copy/completion proof differs"
    );
    record_snapshot(name, &rows, &path, evidence)?;
    evidence.record(json!({"phase":"rollback-proof","checkpoint":name,"migration_id":migration,"store":store,"manifest_sha256":sha(&manifest),"completion_sha256":sha(&complete),"reviewed_source_records_sha256":plan["source_records_sha256"]}))?;
    Ok(RollbackProof {
        rows,
        store,
        manifest,
        complete,
    })
}
pub(super) fn same_rollback(original: &RollbackProof, current: &RollbackProof) -> Result<()> {
    ensure!(
        original.rows.rows == current.rows.rows
            && original.rows.facts == current.rows.facts
            && original.store == current.store
            && original.manifest == current.manifest
            && original.complete == current.complete,
        "Retained rollback bytes/proofs changed after subsequent owner pass"
    );
    Ok(())
}
