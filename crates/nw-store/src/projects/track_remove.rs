//! Prove an empty live track removal in the same owner write transaction.
use super::*;
use nw_domain::projects::track_remove::Input;

pub(super) fn verify_patch(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    header: &ProjectHeader,
    request: &Request,
    changes: &BTreeMap<EntityId, EntityPair>,
) -> Result<()> {
    let invalid_patch = || domain::invalid("Invalid prepared track removal");
    let input: Input = nw_domain::commands::parse(request.params.clone())?;
    let [track_id] = &input.track_ids;
    let Some((Some(track_before), None)) = changes.get(track_id) else {
        return Err(invalid_patch());
    };
    let Some((Some(sequence_before), Some(sequence_after))) = changes.get(&input.sequence_id)
    else {
        return Err(invalid_patch());
    };
    track_before.semantics()?;
    sequence_before.semantics()?;
    let track: Track = track_before.payload("track")?;
    let sequence: Sequence = sequence_before.payload("sequence")?;
    if changes.len() != 2
        || track.sequence_id != input.sequence_id
        || track_before.owner_id.as_ref() != Some(&input.sequence_id)
        || sequence.track_count <= 1
        || sequence.locked
        || track.locked
        || track.clip_count != 0
    {
        return Err(invalid_patch());
    }
    let mut expected = sequence_before.clone();
    expected.update(&json!({"track_count":sequence.track_count - 1}))?;
    if expected.bytes()? != sequence_after.bytes()? {
        return Err(invalid_patch());
    }
    verify_live_edges(
        table,
        header,
        &input.sequence_id,
        track_id,
        sequence.track_count,
    )
}

fn verify_live_edges(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    header: &ProjectHeader,
    sequence: &EntityId,
    track: &EntityId,
    track_count: usize,
) -> Result<()> {
    const MAX_REMOVAL_SCAN_BYTES: usize = 16 * 1024 * 1024;
    // Refuse a live clip index row even if its track count is stale.
    let clips = format!("project-clip/{}/{sequence}/{track}/", header.id);
    if let Some(row) = table.range(clips.as_str()..).map_err(storage)?.next() {
        let (key, _) = row.map_err(storage)?;
        if key.value().starts_with(&clips) {
            return Err(DomainError::new(
                "TRACK_NOT_EMPTY",
                "The track contains clips",
            ));
        }
    }
    if track_count > MAX_ENTITIES {
        return Err(domain::limit(
            "Track count exceeds the admitted project entity limit",
        ));
    }
    let corrupt = || DomainError::new("PROJECT_CORRUPT", "Track or project index differs");
    let tracks = format!("project-track/{}/{sequence}/", header.id);
    let mut indexed = BTreeSet::new();
    for row in table.range(tracks.as_str()..).map_err(storage)? {
        let (key, raw) = row.map_err(storage)?;
        if !key.value().starts_with(&tracks) {
            break;
        }
        if indexed.len() == track_count || raw.value().len() > 1024 {
            return Err(corrupt());
        }
        let summary: TrackSummary = decode(raw.value())?;
        if key.value() != format!("{tracks}{:08x}/{}", summary.order, summary.id)
            || !indexed.insert(summary.id)
        {
            return Err(corrupt());
        }
    }
    if indexed.len() != track_count || !indexed.contains(track) {
        return Err(corrupt());
    }
    // The semantic index omits some disabled or annotation-only edges. Check the
    // raw envelope declarations and preserve those entities without interpreting them.
    let entities = format!("project-entity/{}/", header.id);
    let mut bytes = 0;
    let mut count = 0;
    for row in table.range(entities.as_str()..).map_err(storage)? {
        let (key, raw) = row.map_err(storage)?;
        if !key.value().starts_with(&entities) {
            break;
        }
        let raw = raw.value();
        if count >= MAX_ENTITIES
            || raw.len() > 192 * 1024
            || raw.len() > MAX_REMOVAL_SCAN_BYTES - bytes
        {
            return Err(domain::limit(
                "Track dependency proof exceeds its record or byte limit",
            ));
        }
        bytes += raw.len();
        count += 1;
        let entity: EntityEnvelope = decode(raw)?;
        if entity.project_id != header.id || key.value() != format!("{entities}{}", entity.id) {
            return Err(corrupt());
        }
        if entity.id == *track {
            continue;
        }
        if entity.owner_id.as_ref() == Some(track)
            || entity
                .references
                .iter()
                .any(|reference| &reference.target == track)
        {
            return Err(DomainError::new(
                "TRACK_HAS_DEPENDENTS",
                "The track has live project dependents",
            ));
        }
        if entity.kind == "track"
            && entity.owner_id.as_ref() == Some(sequence)
            && !indexed.remove(&entity.id)
        {
            return Err(corrupt());
        }
    }
    if count != header.entity_count || indexed != BTreeSet::from([track.clone()]) {
        return Err(corrupt());
    }
    Ok(())
}
