//! Commit project, history and index records in the accepted owner transaction.
use super::*;

impl Store {
    pub fn commit_project_with_clock(
        &self,
        principal: &str,
        request: &Request,
        prepared: ProjectCommit,
        clock: impl FnOnce() -> Result<u64>,
    ) -> Result<Response> {
        self.commit_project_records(principal, request, prepared, None, clock)
    }

    pub fn commit_import_and_place_with_clock(
        &self,
        principal: &str,
        request: &Request,
        prepared: ProjectCommit,
        asset: nw_domain::records::Asset,
        clock: impl FnOnce() -> Result<u64>,
    ) -> Result<Response> {
        self.commit_project_records(principal, request, prepared, Some(asset), clock)
    }

    fn commit_project_records(
        &self,
        principal: &str,
        request: &Request,
        prepared: ProjectCommit,
        imported: Option<nw_domain::records::Asset>,
        clock: impl FnOnce() -> Result<u64>,
    ) -> Result<Response> {
        if imported.is_some() != (request.command.id == domain::import_place::COMMAND) {
            return Err(domain::invalid(
                "Only import and place may insert an admitted asset with its project edit",
            ));
        }
        prepared.patch.validate()?;
        self.commit_composed_with_clock(principal, request, clock, |table, _now| {
            let mut header = prepared.header.clone(); let project = header.id.clone();
            let header_key = format!("project/{project}");
            let current = table_raw(table, &header_key)?;
            if current != prepared.expected_header { return Err(DomainError::new("STALE_REVISION", "Project changed before atomic acceptance")); }
            let creating = current.is_none();
            if creating {
                if request.command.id != "projects.create" || header.revision != Revision(0) { return Err(domain::invalid("Invalid project creation acceptance")); }
                let mut count = 0;
                for row in table.range("project/"..).map_err(storage)? {
                    let (key, _) = row.map_err(storage)?; if !key.value().starts_with("project/") { break; }
                    count += 1; if count >= 64 { return Err(domain::limit("At most 64 projects are admitted")); }
                }
            } else {
                header = serde_json::from_str(current.as_deref().expect("Existing header checked above")).map_err(storage)?;
                if header.id != project || request.project.as_ref().map(|p| p.id.as_str()) != Some(project.as_str()) { return Err(domain::invalid("Project envelope and stored identity differ")); }
                let history_matches = match request.command.id.as_str() {
                    "history.undo" => matches!(&prepared.history_action, HistoryAction::Undo(_)),
                    "history.redo" => matches!(&prepared.history_action, HistoryAction::Redo(_)),
                    command => matches!(&prepared.history_action, HistoryAction::Normal)
                        && domain::authorization::requirements(command).is_some_and(|requirement| {
                            requirement.project_action == Some(domain::authorization::ProjectAction::Edit)
                        }),
                };
                if !history_matches { return Err(domain::invalid("Project command and prepared history action differ")); }
                header.writable()?;
                let expected = request.project.as_ref().and_then(|p| p.expected_revision.as_deref()).ok_or_else(|| domain::invalid("Project write revision required"))?;
                if Revision::parse(expected)? != header.revision { return Err(DomainError::new("STALE_REVISION", "Expected revision differs from current project")); }
            }
            for (key, expected_hash) in &prepared.expected_records {
                let raw = table_raw(table, key)?.ok_or_else(DomainError::object_not_found)?;
                if domain::hash(raw.as_bytes()) != *expected_hash { return Err(DomainError::new("SOURCE_CHANGED", "Referenced acceptance fact changed")); }
            }
            if !creating && prepared.patch.changes.is_empty() && matches!(&prepared.history_action, HistoryAction::Normal) {
                if imported.is_some() { return Err(domain::invalid("Import requires a placement in the same edit")); }
                if request.command.id == domain::track_remove::COMMAND { return Err(domain::invalid("Track removal requires an exact track and sequence patch")); }
                let history: ProjectHistory = table_value(table, &format!("project-history/{project}"))?.ok_or_else(|| DomainError::new("PROJECT_CORRUPT", "Project history checkpoint missing"))?;
                return Ok(json!({"project_id":project,"base_revision":header.revision,"revision":header.revision,"operation_id":prepared.operation_id,"created":prepared.created,"changed_ids":[],"history":history.summary(),"no_change":true}));
            }
            let mut changes = BTreeMap::new();
            for change in &prepared.patch.changes {
                let key = entity_key(&project, &change.id);
                if table_raw(table, &key)? != change.before { return Err(DomainError::new("STALE_REVISION", "Expected entity before-image differs")); }
                let before: Option<EntityEnvelope> = change.before.as_ref().map(|raw| serde_json::from_str(raw).map_err(storage)).transpose()?;
                let after: Option<EntityEnvelope> = change.after.as_ref().map(|raw| serde_json::from_str(raw).map_err(storage)).transpose()?;
                for entity in before.iter().chain(after.iter()) { if entity.project_id != project || entity.id != change.id { return Err(domain::invalid("Cross-project entity change")); } }
                changes.insert(change.id.clone(), (before, after));
            }
            if request.command.id == domain::track_remove::COMMAND {
                super::track_remove::verify_patch(table, &header, request, &changes)?;
            }
            let mut rows: BTreeMap<String, Option<Vec<u8>>> = BTreeMap::new();
            if let Some(asset) = imported {
                import_place::stage_asset(table, &mut rows, &changes, &prepared.created, principal, asset)?;
            }
            for (before, after) in changes.values() {
                if let Some(entity) = before {
                    for (key, expected) in index_rows(table, &header, entity, &changes, false)? {
                        let actual = table.get(key.as_str()).map_err(storage)?;
                        if actual.as_ref().map(|v| v.value()) != Some(expected.as_slice()) { return Err(DomainError::new("PROJECT_CORRUPT", "Expected entity index before-image differs")); }
                        rows.insert(key, None);
                    }
                }
                if let Some(entity) = after {
                    for (key, data) in index_rows(table, &header, entity, &changes, true)? { rows.insert(key, Some(data)); }
                }
            }
            if rows.len() > MAX_INDEX_WRITES { return Err(domain::limit("Project edit exceeds 512 index writes")); }
            let mut entity_count = header.entity_count as i64; let mut sequence_count = header.sequence_count as i64;
            for (before, after) in changes.values() {
                entity_count += i64::from(after.is_some()) - i64::from(before.is_some());
                sequence_count += i64::from(after.as_ref().is_some_and(|e| e.kind == "sequence")) - i64::from(before.as_ref().is_some_and(|e| e.kind == "sequence"));
            }
            if !(0..=MAX_ENTITIES as i64).contains(&entity_count) || sequence_count < 0 { return Err(domain::limit("Project entity/count budget exceeded")); }
            for change in &prepared.patch.changes { rows.insert(entity_key(&project, &change.id), change.after.as_ref().map(|raw| raw.as_bytes().to_vec())); }
            let history_key = format!("project-history/{project}");
            let mut history: ProjectHistory = table_value(table, &history_key)?.unwrap_or_default();
            let base = header.revision;
            let mut retained_delta: BTreeMap<EntityId, i64> = BTreeMap::new();
            if !creating {
                header.revision = header.revision.next()?;
                let patch_id = match &prepared.history_action {
                    HistoryAction::Normal => {
                        for entry in history.redo.drain(..) {
                            history.retained_bytes = history.retained_bytes.saturating_sub(entry.bytes);
                            rows.insert(format!("project-patch/{project}/{}", entry.id), None);
                            for id in entry.source_ids { *retained_delta.entry(id).or_default() -= 1; }
                        }
                        let stored = StoredPatch { forward: prepared.patch.clone(), inverse: prepared.patch.inverse() };
                        let bytes = encode(&stored)?;
                        if bytes.len() > MAX_PATCH_BYTES { return Err(domain::limit("Original patch exceeds 128 KiB")); }
                        let source_ids = patch_sources(&prepared.patch)?;
                        if source_ids.len() > HISTORY_SOURCES { return Err(domain::limit("One original operation exceeds retained source headroom")); }
                        for id in &source_ids { *retained_delta.entry(id.clone()).or_default() += 1; }
                        history.retained_bytes += bytes.len();
                        history.undo.push(HistoryEntry { id: prepared.operation_id.clone(), revision: header.revision, bytes: bytes.len(), source_ids });
                        rows.insert(format!("project-patch/{project}/{}", prepared.operation_id), Some(bytes));
                        while history.undo.len() + history.redo.len() > HISTORY_OPERATIONS || history.retained_bytes > HISTORY_BYTES || retained_source_count(&history) > HISTORY_SOURCES {
                            let entry = history.undo.remove(0); history.retained_bytes -= entry.bytes; history.history_floor = header.revision.0;
                            rows.insert(format!("project-patch/{project}/{}", entry.id), None);
                            for id in entry.source_ids { *retained_delta.entry(id).or_default() -= 1; }
                        }
                        prepared.operation_id.clone()
                    }
                    HistoryAction::Undo(id) => {
                        let entry = history.undo.pop().ok_or_else(|| DomainError::new("NOTHING_TO_UNDO", "No retained undo operation"))?;
                        if entry.id != *id { return Err(DomainError::new("STALE_REVISION", "Undo stack changed")); }
                        history.redo.push(entry); id.clone()
                    }
                    HistoryAction::Redo(id) => {
                        let entry = history.redo.pop().ok_or_else(|| DomainError::new("NOTHING_TO_REDO", "No retained redo operation"))?;
                        if entry.id != *id { return Err(DomainError::new("STALE_REVISION", "Redo stack changed")); }
                        history.undo.push(entry); id.clone()
                    }
                };
                header.change_digest = domain::hash(&encode(&prepared.patch)?);
                let journal = json!({"schema_version":1,"operation_id":prepared.operation_id,"original_patch_id":patch_id,"actor":principal,"command":request.command,"before_revision":base,"after_revision":header.revision,"change_digest":header.change_digest,"forward_sha256":domain::hash(&encode(&prepared.patch)?),"inverse_sha256":domain::hash(&encode(&prepared.patch.inverse())?),"changed_ids":prepared.patch.changes.iter().map(|c|&c.id).collect::<Vec<_>>()});
                let journal_bytes = encode(&journal)?;
                // 512 * 16KiB is the independent 8MiB compensation metadata ceiling.
                if journal_bytes.len() > 16 * 1024 { return Err(domain::limit("Operation journal metadata exceeds 16 KiB")); }
                rows.insert(format!("project-op/{project}/{:020}", header.revision.0), Some(journal_bytes));
                if header.revision.0 > JOURNAL_OPERATIONS {
                    let expired = header.revision.0 - JOURNAL_OPERATIONS;
                    rows.insert(format!("project-op/{project}/{expired:020}"), None); history.journal_floor = expired + 1;
                }
            }
            history.history_floor = history.undo.iter().chain(history.redo.iter()).map(|entry| entry.revision.0).min().unwrap_or(header.revision.0);
            let mut live_delta: BTreeMap<EntityId, i64> = BTreeMap::new();
            for (before, after) in changes.values() {
                for (entity, direction) in [(before, -1), (after, 1)] {
                    if let Some(entity) = entity {
                        if entity.kind == "clip" { let clip: Clip = entity.payload("clip")?; *live_delta.entry(clip.source_id).or_default() += direction; }
                        if entity.kind == "source_binding" { *live_delta.entry(entity.id.clone()).or_default() += direction; }
                    }
                }
            }
            live_delta.retain(|_, delta| *delta != 0);
            retained_delta.retain(|_, delta| *delta != 0);
            let sources: BTreeSet<_> = live_delta.keys().chain(retained_delta.keys()).cloned().collect();
            for source in sources {
                let key = format!("project-reference/{project}/{source}");
                let current: Value = table_value(table, &key)?.unwrap_or(json!({"live":0,"history":0}));
                let live = current["live"].as_i64().unwrap_or(0) + live_delta.get(&source).copied().unwrap_or(0);
                let retained = current["history"].as_i64().unwrap_or(0) + retained_delta.get(&source).copied().unwrap_or(0);
                if live < 0 || retained < 0 { return Err(DomainError::new("PROJECT_CORRUPT", "Source reference counter underflow")); }
                rows.insert(key, if live == 0 && retained == 0 { None } else { Some(encode(&json!({"live":live,"history":retained}))?) });
            }
            header.entity_count = entity_count as usize; header.sequence_count = sequence_count as usize;
            header.materialized_revision = header.revision;
            let header_bytes = encode(&header)?;
            if header_bytes.len() > 64 * 1024 { return Err(domain::limit("Project header exceeds its bounded section")); }
            rows.insert(format!("project-history-summary/{project}"), Some(encode(&history.summary())?));
            rows.insert(history_key, Some(encode(&history)?)); rows.insert(header_key, Some(header_bytes));
            let index_reference_writes = rows.keys().filter(|key| ["project-bin/", "project-track/", "project-clip/", "project-marker/", "project-dependency/", "project-reference/"].iter().any(|prefix| key.starts_with(prefix))).count();
            if index_reference_writes > MAX_INDEX_WRITES { return Err(domain::limit("Project index and retained reference writes exceed 512")); }
            let additions = rows.iter().filter(|(_, data)| data.is_some()).try_fold(0u64, |count, (key, _)| -> Result<u64> { Ok(count + u64::from(table.get(key.as_str()).map_err(storage)?.is_none())) })?;
            let removals = rows.iter().filter(|(_, data)| data.is_none()).try_fold(0u64, |count, (key, _)| -> Result<u64> { Ok(count + u64::from(table.get(key.as_str()).map_err(storage)?.is_some())) })?;
            if table.len().map_err(storage)?.saturating_add(additions).saturating_sub(removals) + 2 > PROJECT_GENERATION_LIMIT { return Err(domain::limit("Generation project headroom exhausted; no records were evicted")); }
            for (key, data) in rows {
                match data {
                    Some(data) => { if data.len() > MAX_RECORD { return Err(domain::limit("Project record exceeds 8 MiB")); } table.insert(key.as_str(), data.as_slice()).map_err(storage)?; }
                    None => { table.remove(key.as_str()).map_err(storage)?; }
                }
            }
            #[cfg(test)]
            if self.project_fail_after_rows.swap(false, std::sync::atomic::Ordering::SeqCst) {
                return Err(DomainError::new("INJECTED_PROJECT_FAILURE", "Injected after project rows and before receipt/clock commit"));
            }
            if creating { Ok(json!({"project_id":project,"root_bin_id":header.root_bin_id,"revision":header.revision,"history":{"can_undo":false,"can_redo":false}})) }
            else { Ok(json!({"project_id":project,"base_revision":base,"revision":header.revision,"operation_id":prepared.operation_id,"created":prepared.created,"changed_ids":prepared.patch.changes.iter().map(|c|&c.id).collect::<Vec<_>>(),"history":history.summary()})) }
        })
    }
}
fn retained_source_count(history: &ProjectHistory) -> usize {
    history
        .undo
        .iter()
        .chain(&history.redo)
        .flat_map(|entry| entry.source_ids.iter())
        .collect::<BTreeSet<_>>()
        .len()
}
fn patch_sources(patch: &ProjectPatch) -> Result<Vec<EntityId>> {
    let mut ids = BTreeSet::new();
    for change in &patch.changes {
        for raw in [&change.before, &change.after].into_iter().flatten() {
            let entity: EntityEnvelope = serde_json::from_str(raw).map_err(storage)?;
            if entity.kind == "clip" {
                ids.insert(entity.payload::<Clip>("clip")?.source_id);
            }
            if entity.kind == "source_binding" {
                ids.insert(entity.id);
            }
        }
    }
    Ok(ids.into_iter().collect())
}
pub(super) fn index_rows(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    header: &ProjectHeader,
    entity: &EntityEnvelope,
    changes: &BTreeMap<EntityId, EntityPair>,
    after: bool,
) -> Result<Vec<(String, Vec<u8>)>> {
    let project = &header.id;
    let mut rows = Vec::new();
    if let Some(owner) = &entity.owner_id
        && ["sequence", "source_binding", "bin"].contains(&entity.kind.as_str())
    {
        rows.push((
            format!(
                "project-bin/{project}/{owner}/{}/{id}",
                hex::encode(entity.label.as_bytes()),
                id = entity.id
            ),
            encode(&ProjectItemSummary {
                label_id: domain::asset_labels::read(entity)?,
                id: entity.id.clone(),
                kind: entity.kind.clone(),
                name: entity.label.clone(),
                scene_range: if entity.kind == "source_binding" && entity.known() {
                    match entity.payload::<SourceBinding>("source_binding")? {
                        SourceBinding::Registered { scene_range, .. } => scene_range,
                        SourceBinding::SolidColor { .. } => None,
                    }
                } else {
                    None
                },
            })?,
        ));
    }
    if entity.kind == "track" {
        let track: Track = entity.payload("track")?;
        rows.push((
            format!(
                "project-track/{project}/{}/{:08x}/{}",
                track.sequence_id, track.order, entity.id
            ),
            encode(&TrackSummary {
                id: entity.id.clone(),
                kind: track.kind,
                name: entity.label.clone(),
                order: track.order,
                clip_count: track.clip_count,
                enabled: entity.enabled,
                locked: track.locked,
                gain_centidb: entity.track_gain_centidb()?,
            })?,
        ));
    }
    if entity.kind == "sequence_marker" && entity.kind_version == 1 {
        let marker: SequenceMarker = entity.payload("sequence_marker")?;
        let owner = entity
            .owner_id
            .as_ref()
            .ok_or_else(|| domain::invalid("Sequence marker has no owner"))?;
        let sequence: EntityEnvelope = table_value(table, &entity_key(project, owner))?
            .ok_or_else(DomainError::object_not_found)?;
        let settings = sequence.payload::<Sequence>("sequence")?;
        let position = marker.position_on(settings.settings.frame_rate)?;
        if entity.semantic_scope != "annotation" {
            return Err(domain::invalid(
                "Sequence marker payload or ownership differs",
            ));
        }
        rows.push((
            format!(
                "project-marker/{project}/{owner}/{position:016x}/{}",
                entity.id
            ),
            encode(&MarkerSummary {
                id: entity.id.clone(),
                name: entity.label.clone(),
                at: marker.at,
                length: marker.length,
                color: marker.color,
                kind: marker.kind,
                comment: marker.comment,
            })?,
        ));
    }
    if entity.kind == "clip" {
        let clip: Clip = entity.payload("clip")?;
        let track_entity = changes
            .get(&clip.track_id)
            .and_then(|(before, next)| {
                if after {
                    next.as_ref()
                } else {
                    before.as_ref()
                }
            })
            .cloned()
            .or(table_value(table, &entity_key(project, &clip.track_id))?)
            .ok_or_else(DomainError::object_not_found)?;
        let track: Track = track_entity.payload("track")?;
        let tick = grid_tick(clip.sequence_start, track.grid)?;
        rows.push((
            format!(
                "project-clip/{project}/{}/{}/{tick:016x}/{}",
                clip.sequence_id, clip.track_id, entity.id
            ),
            encode(&ClipSummary {
                label_id: domain::asset_labels::read(entity)?,
                id: entity.id.clone(),
                track_id: clip.track_id,
                source_id: clip.source_id,
                sequence_start: clip.sequence_start,
                duration: clip.duration,
            })?,
        ));
        if let Some(group) = clip.link_group_id {
            rows.push((
                format!("project-dependency/{project}/{group}/{}", entity.id),
                encode(&entity.id)?,
            ));
        }
    }
    for reference in &entity.references {
        if ["semantic_input", "link"].contains(&reference.role.as_str()) {
            rows.push((
                format!(
                    "project-dependency/{project}/{}/{}",
                    reference.target, entity.id
                ),
                encode(&entity.id)?,
            ));
        }
    }
    let targets = if !entity.envelope_semantics_supported() {
        // Envelope support is independent of whether a payload codec is known.
        vec![header.root_bin_id.clone()]
    } else if !entity.known() && entity.enabled && entity.semantic_scope != "annotation" {
        match entity.semantic_scope.as_str() {
            "project" => vec![header.root_bin_id.clone()],
            "track" | "sequence" => {
                let mut targets = BTreeSet::new();
                let mut ancestors = BTreeMap::new();
                for target in entity
                    .owner_id
                    .iter()
                    .chain(entity.references.iter().map(|r| &r.target))
                {
                    targets.insert(scope_ancestor(
                        table,
                        header,
                        target,
                        &entity.semantic_scope,
                        changes,
                        after,
                        &mut ancestors,
                    )?);
                }
                if targets.is_empty() {
                    return Err(domain::invalid(
                        "Scoped semantic node requires an ancestor target",
                    ));
                }
                targets.into_iter().collect()
            }
            _ => entity
                .owner_id
                .iter()
                .cloned()
                .chain(entity.references.iter().map(|r| r.target.clone()))
                .collect(),
        }
    } else {
        Vec::new()
    };
    for target in targets {
        rows.push((
            format!("project-dependency/{project}/{target}/{}", entity.id),
            encode(&entity.id)?,
        ));
    }
    Ok(rows)
}
// Resolve declared scope through bounded ownership, including newly prepared ancestors.
fn scope_ancestor(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    header: &ProjectHeader,
    target: &EntityId,
    kind: &str,
    changes: &BTreeMap<EntityId, EntityPair>,
    after: bool,
    ancestors: &mut BTreeMap<EntityId, EntityEnvelope>,
) -> Result<EntityId> {
    let mut next = target.clone();
    let mut seen = BTreeSet::new();
    loop {
        if !seen.insert(next.clone()) {
            return Err(domain::invalid("Semantic scope ownership cycle"));
        }
        if seen.len() > MAX_CLOSURE {
            return Err(domain::limit("Semantic scope ancestor budget exceeded"));
        }
        let entity = if let Some(entity) = ancestors.get(&next) {
            entity.clone()
        } else {
            if ancestors.len() >= MAX_CLOSURE {
                return Err(domain::limit("Declared scope targets exceed 256 ancestors"));
            }
            let entity: EntityEnvelope = if let Some((before, following)) = changes.get(&next) {
                (if after { following } else { before })
                    .clone()
                    .ok_or_else(DomainError::object_not_found)?
            } else {
                table_value(table, &entity_key(&header.id, &next))?
                    .ok_or_else(DomainError::object_not_found)?
            };
            ancestors.insert(next.clone(), entity.clone());
            entity
        };
        if entity.id != next || entity.project_id != header.id {
            return Err(domain::invalid("Semantic scope target identity differs"));
        }
        entity.validate()?;
        if entity.kind == kind {
            return Ok(next);
        }
        next = entity
            .owner_id
            .ok_or_else(|| domain::invalid("Declared semantic scope has no matching ancestor"))?;
    }
}
