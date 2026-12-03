//! Indexed project MVCC reads and atomic project/history/receipt acceptance in versioned_records.
use super::*;
use nw_domain::projects::{self as domain, edit::ProjectRead, views::*, *};
use redb::ReadableTableMetadata;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
mod catalog;
mod import_place;
mod render;
mod restoration;
mod snapshot;
mod track_remove;
mod writes;
use writes::index_rows;

pub(crate) use restoration::validate as validate_restored_record;
pub(crate) use restoration::validate_project as validate_restored_project;

const HISTORY_OPERATIONS: usize = 256;
const HISTORY_BYTES: usize = 32 * 1024 * 1024;
// Reserve three quarters of the unchanged 512 index/reference-write allowance
// for a branch edit. Evict complete oldest originals; never drop current sources.
const HISTORY_SOURCES: usize = MAX_INDEX_WRITES / 4;
const JOURNAL_OPERATIONS: u64 = 512;
const PROJECT_GENERATION_LIMIT: u64 = 48000;
const PAGE_BYTES: usize = 240 * 1024;

pub struct ProjectReadSnapshot {
    read: live::Read,
    header: ProjectHeader,
    header_raw: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: OperationId,
    pub revision: Revision,
    pub bytes: usize,
    pub source_ids: Vec<EntityId>,
}
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProjectHistory {
    pub undo: Vec<HistoryEntry>,
    pub redo: Vec<HistoryEntry>,
    pub retained_bytes: usize,
    pub history_floor: u64,
    pub journal_floor: u64,
}
impl ProjectHistory {
    pub fn summary(&self) -> Value {
        json!({"can_undo":!self.undo.is_empty(),"can_redo":!self.redo.is_empty(),"retained_operations":self.undo.len()+self.redo.len(),"retained_bytes":self.retained_bytes,"history_floor":self.history_floor.to_string(),"journal_floor":self.journal_floor.to_string()})
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredPatch {
    pub forward: ProjectPatch,
    pub inverse: ProjectPatch,
}
#[derive(Debug, Clone)]
pub enum HistoryAction {
    Normal,
    Undo(OperationId),
    Redo(OperationId),
}
pub struct ProjectCommit {
    pub header: ProjectHeader,
    pub expected_header: Option<String>,
    pub patch: ProjectPatch,
    pub operation_id: OperationId,
    pub history_action: HistoryAction,
    pub created: Value,
    pub expected_records: Vec<(String, String)>,
}
pub struct IndexedPage {
    pub items: Vec<Value>,
    pub next_key: Option<String>,
    pub total_count: usize,
    pub count_accuracy: String,
    pub scanned: usize,
}
type EntityPair = (Option<EntityEnvelope>, Option<EntityEnvelope>);

fn entity_key(project: &ProjectId, entity: &EntityId) -> String {
    format!("project-entity/{project}/{entity}")
}
fn table_raw(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    key: &str,
) -> Result<Option<String>> {
    bounded_table_raw(table, key, MAX_RECORD)
}
fn bounded_table_raw(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    key: &str,
    maximum: usize,
) -> Result<Option<String>> {
    table
        .get(key)
        .map_err(storage)?
        .map(|v| {
            if v.value().len() > maximum {
                return Err(domain::limit(
                    "Project detail record exceeds its bounded section",
                ));
            }
            std::str::from_utf8(v.value())
                .map(str::to_owned)
                .map_err(storage)
        })
        .transpose()
}
fn table_value<T: DeserializeOwned>(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    key: &str,
) -> Result<Option<T>> {
    table
        .get(key)
        .map_err(storage)?
        .map(|v| decode(v.value()))
        .transpose()
}
fn bounded_range(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    prefix: &str,
    after: Option<&str>,
    limit: usize,
    budget: usize,
    sort: domain::asset_query::Sort,
) -> Result<(Vec<(String, Value)>, bool)> {
    if limit == 0 || limit > 513 || budget > PAGE_BYTES {
        return Err(domain::limit("Invalid indexed page budget"));
    }
    if after.is_some_and(|a| !a.starts_with(prefix)) {
        return Err(domain::invalid("Cursor key is outside the requested index"));
    }
    use domain::asset_query::Sort::{NameAsc, NameDesc};
    use std::ops::Bound::{Excluded, Included, Unbounded};
    // Materialized index suffixes contain only ASCII hex, separators and IDs.
    let upper = format!("{prefix}\u{10ffff}");
    let bounds = match sort {
        NameAsc => (after.map_or(Included(prefix), Excluded), Unbounded),
        NameDesc => (Included(prefix), Excluded(after.unwrap_or(&upper))),
    };
    let mut indexed = table.range(bounds).map_err(storage)?;
    let mut rows = Vec::new();
    let mut bytes = 0;
    while let Some(row) = match sort {
        NameAsc => indexed.next(),
        NameDesc => indexed.next_back(),
    } {
        let (key, data) = row.map_err(storage)?;
        let key = key.value();
        if !key.starts_with(prefix) {
            break;
        }
        if rows.len() == limit || bytes + data.value().len() + 1 > budget {
            if rows.is_empty() {
                return Err(domain::limit("One summary exceeds the page byte budget"));
            }
            return Ok((rows, true));
        }
        bytes += data.value().len() + 1;
        rows.push((key.to_owned(), decode(data.value())?));
    }
    Ok((rows, false))
}
fn validate_checkpoint(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    header: &ProjectHeader,
) -> Result<()> {
    if header.revision.0 > 0 {
        let journal: Value = table_value(
            table,
            &format!("project-op/{}/{:020}", header.id, header.revision.0),
        )?
        .ok_or_else(|| {
            DomainError::new(
                "PROJECT_CORRUPT",
                "Latest committed change journal is missing",
            )
        })?;
        if journal["after_revision"] != header.revision.to_string()
            || journal["change_digest"] != header.change_digest
        {
            return Err(DomainError::new(
                "PROJECT_CORRUPT",
                "Latest committed change facts differ",
            ));
        }
    }
    Ok(())
}
impl Store {
    pub fn project_creator(&self, id: &str) -> Result<String> {
        validate_id(id)?;
        let read = self.db.begin_read().map_err(storage)?;
        let table = read.open_table(RECORDS).map_err(storage)?;
        let raw = bounded_table_raw(&table, &format!("project/{id}"), 64 * 1024)?
            .ok_or_else(DomainError::object_not_found)?;
        #[derive(Deserialize)]
        struct Identity {
            id: ProjectId,
            creator: String,
        }
        let identity: Identity = serde_json::from_str(&raw).map_err(storage)?;
        if identity.id.as_str() != id {
            return Err(DomainError::new(
                "PROJECT_CORRUPT",
                "Project key identity differs",
            ));
        }
        Ok(identity.creator)
    }
    pub fn project_fact_hash(&self, key: &str) -> Result<String> {
        let read = self.db.begin_read().map_err(storage)?;
        let table = read.open_table(RECORDS).map_err(storage)?;
        let raw = table_raw(&table, key)?.ok_or_else(DomainError::object_not_found)?;
        Ok(domain::hash(raw.as_bytes()))
    }
    pub fn project_read(&self, id: &str) -> Result<ProjectReadSnapshot> {
        let id = ProjectId::parse(id)?;
        let read = self.db.begin_read().map_err(storage)?;
        let (header_raw, header) = {
            let table = read.open_table(RECORDS).map_err(storage)?;
            let raw = bounded_table_raw(&table, &format!("project/{id}"), 64 * 1024)?
                .ok_or_else(DomainError::object_not_found)?;
            let header: ProjectHeader = serde_json::from_str(&raw).map_err(storage)?;
            if header.extensions.len() > 64 {
                return Err(domain::limit(
                    "Project header has too many opaque extension fields",
                ));
            }
            if header.id != id || header.materialized_revision != header.revision {
                return Err(DomainError::new(
                    "PROJECT_CORRUPT",
                    "Project identity/checkpoint mismatch",
                ));
            }
            validate_checkpoint(&table, &header)?;
            (raw, header)
        };
        Ok(ProjectReadSnapshot {
            read,
            header,
            header_raw,
        })
    }
    pub fn project_generation_bytes(&self) -> Result<u64> {
        std::fs::metadata(self.db.path()?.join("store.redb"))
            .map(|m| m.len())
            .map_err(storage)
    }
}

/// HMAC binds project cursors to a per-ticket random secret without changing legacy cursor encoding.
pub fn cursor_mac(secret: &[u8], payload: &[u8]) -> String {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(secret).expect("HMAC accepts arbitrary key lengths");
    mac.update(payload);
    hex::encode(mac.finalize().into_bytes())
}

#[cfg(test)]
pub(super) fn exercise_atomic_projects() {
    use nw_domain::projects::edit::{AllocatedIds, ProjectEditIntent, resolve_edit};
    use std::collections::VecDeque;
    let temporary = tempfile::tempdir().unwrap();
    let store = Store::open(temporary.path()).unwrap();
    let project = ProjectId::parse(Uuid::new_v4().to_string()).unwrap();
    let root = EntityId::parse(Uuid::new_v4().to_string()).unwrap();
    let header = ProjectHeader {
        envelope_version: 1,
        schema_major: 1,
        id: project.clone(),
        creator: "atomic-project".into(),
        name: "Atomic project".into(),
        revision: Revision(0),
        root_bin_id: root.clone(),
        entity_count: 0,
        sequence_count: 0,
        history_root: format!("project-history/{project}"),
        materialized_revision: Revision(0),
        change_digest: String::new(),
        compatibility: "supported".into(),
        extensions: BTreeMap::new(),
    };
    let entity = EntityEnvelope::new(
        &project,
        root.clone(),
        "bin",
        None,
        "Root".into(),
        &Bin {
            member_count: 0,
            locked: false,
        },
    )
    .unwrap();
    let scope = store.issue_scope("atomic-project", 200).unwrap();
    let mut create = Request::query("projects.create", json!({"name":"Atomic project"}));
    create.replay_scope = Some(scope.clone());
    create.idempotency_key = Some("atomic-create".into());
    let creation = || ProjectCommit {
        header: header.clone(),
        expected_header: None,
        patch: ProjectPatch {
            changes: vec![EntityChange {
                id: root.clone(),
                before: None,
                after: Some(entity.bytes().unwrap()),
            }],
        },
        operation_id: OperationId::parse(Uuid::new_v4().to_string()).unwrap(),
        history_action: HistoryAction::Normal,
        created: json!({}),
        expected_records: Vec::new(),
    };
    store
        .project_fail_after_rows
        .store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(
        store
            .commit_project_with_clock("atomic-project", &create, creation(), || Ok(201))
            .unwrap_err()
            .code,
        "INJECTED_PROJECT_FAILURE"
    );
    assert!(
        store
            .get::<Value>(&format!("project/{project}"))
            .unwrap()
            .is_none()
    );
    assert!(
        store
            .get::<Value>(&format!("project-entity/{project}/{root}"))
            .unwrap()
            .is_none()
    );
    assert!(
        store
            .get::<Value>(&format!("project-history/{project}"))
            .unwrap()
            .is_none()
    );
    assert!(
        store
            .replay("atomic-project", &create, 201)
            .unwrap()
            .is_none()
    );
    let accepted = store
        .commit_project_with_clock("atomic-project", &create, creation(), || Ok(201))
        .unwrap();
    let read = store.project_read(project.as_str()).unwrap();
    let input = SequenceInput {
        name: "Sequence".into(),
        settings: SequenceSettings {
            width: 64,
            height: 48,
            frame_rate: nw_domain::time::Rational::new(4, 1).unwrap(),
            sample_rate: 48000,
            audio_layout: "stereo".into(),
            composition: None,
        },
        tracks: vec![TrackInput {
            kind: TrackKind::Video,
            name: "Video".into(),
        }],
    };
    let mut request = Request::query("sequences.create", serde_json::to_value(&input).unwrap());
    request.project = Some(nw_domain::commands::ProjectRef {
        id: project.to_string(),
        expected_revision: Some("0".into()),
    });
    request.replay_scope = Some(scope);
    request.idempotency_key = Some("atomic-sequence".into());
    let resolved = resolve_edit(
        &read,
        ProjectEditIntent::Sequence(input),
        AllocatedIds(
            (0..4)
                .map(|_| EntityId::parse(Uuid::new_v4().to_string()).unwrap())
                .collect::<VecDeque<_>>(),
        ),
    )
    .unwrap();
    let preparation = || ProjectCommit {
        header: read.header().clone(),
        expected_header: Some(read.header_raw().into()),
        patch: resolved.forward.clone(),
        operation_id: OperationId::parse(Uuid::new_v4().to_string()).unwrap(),
        history_action: HistoryAction::Normal,
        created: resolved.created.clone(),
        expected_records: Vec::new(),
    };
    store
        .project_fail_after_rows
        .store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(
        store
            .commit_project_with_clock("atomic-project", &request, preparation(), || Ok(202))
            .unwrap_err()
            .code,
        "INJECTED_PROJECT_FAILURE"
    );
    assert_eq!(
        store
            .project_read(project.as_str())
            .unwrap()
            .header()
            .revision,
        Revision(0)
    );
    assert!(
        read.bin_page(&root, None, 128, PAGE_BYTES)
            .unwrap()
            .items
            .is_empty()
    );
    assert!(
        store
            .list::<Value>(&format!("project-op/{project}/"), 10)
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .list::<Value>(&format!("project-patch/{project}/"), 10)
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .replay("atomic-project", &request, 202)
            .unwrap()
            .is_none()
    );
    let changed = store
        .commit_project_with_clock("atomic-project", &request, preparation(), || Ok(202))
        .unwrap();
    assert_eq!(changed.result.as_ref().unwrap()["revision"], "1");
    assert!(
        read.bin_page(&root, None, 128, PAGE_BYTES)
            .unwrap()
            .items
            .is_empty(),
        "Old real MVCC read stays at revision zero"
    );
    drop(read);
    drop(store);
    let store = Store::open(temporary.path()).unwrap();
    let read = store.project_read(project.as_str()).unwrap();
    assert_eq!(read.header().revision, Revision(1));
    assert_eq!(
        read.bin_page(&root, None, 128, PAGE_BYTES)
            .unwrap()
            .items
            .len(),
        1
    );
    assert_eq!(
        store
            .replay("atomic-project", &create, 203)
            .unwrap()
            .unwrap()
            .receipt_id,
        accepted.receipt_id
    );
    assert_eq!(
        store
            .replay("atomic-project", &request, 203)
            .unwrap()
            .unwrap()
            .receipt_id,
        changed.receipt_id
    );
    drop(read);
    let mut revision = Revision(1);
    for ordinal in 0..514 {
        let snapshot = store.project_read(project.as_str()).unwrap();
        let history = snapshot.history().unwrap();
        let undo = ordinal % 2 == 0;
        let entry = if undo {
            history.undo.last()
        } else {
            history.redo.last()
        }
        .unwrap();
        let stored = snapshot.patch(&entry.id).unwrap();
        let mut compensate = Request::query(
            if undo { "history.undo" } else { "history.redo" },
            json!({}),
        );
        compensate.project = Some(nw_domain::commands::ProjectRef {
            id: project.to_string(),
            expected_revision: Some(revision.to_string()),
        });
        compensate.replay_scope = request.replay_scope.clone();
        compensate.idempotency_key = Some(format!("bounded-compensation-{ordinal}"));
        let prepared = ProjectCommit {
            header: snapshot.header().clone(),
            expected_header: Some(snapshot.header_raw().into()),
            patch: if undo { stored.inverse } else { stored.forward },
            operation_id: OperationId::parse(Uuid::new_v4().to_string()).unwrap(),
            history_action: if undo {
                HistoryAction::Undo(entry.id.clone())
            } else {
                HistoryAction::Redo(entry.id.clone())
            },
            created: json!({}),
            expected_records: Vec::new(),
        };
        drop(snapshot);
        let response =
            store
                .commit_project_with_clock("atomic-project", &compensate, prepared, || {
                    Ok(204 + ordinal)
                })
                .unwrap();
        revision = revision.next().unwrap();
        assert_eq!(response.result.unwrap()["revision"], revision.to_string());
    }
    assert_eq!(
        store
            .list::<Value>(&format!("project-op/{project}/"), 512)
            .unwrap()
            .len(),
        512
    );
    assert_eq!(
        store
            .list::<Value>(&format!("project-patch/{project}/"), 2)
            .unwrap()
            .len(),
        1
    );
    let snapshot = store.project_read(project.as_str()).unwrap();
    assert_eq!(snapshot.history().unwrap().undo.len(), 1);
    assert!(snapshot.history().unwrap().redo.is_empty());
    assert_eq!(snapshot.header().revision, Revision(515));
    assert!(snapshot.history().unwrap().journal_floor > 1);
    // Independent per-project ownership is rooted in UUID, not either data root.
    let lease = nw_platform::project_lease::ProjectWriterLease::acquire(&project).unwrap();
    assert!(nw_platform::project_lease::ProjectWriterLease::acquire(&project).is_err());
    drop(lease);
    let _reacquired = nw_platform::project_lease::ProjectWriterLease::acquire(&project).unwrap();
    regressions::run();
    render::exercise_compiler_admission();
    drop(snapshot);
    restoration::exercise_known_corruption(&store, &project);
}

#[cfg(test)]
mod regressions;
