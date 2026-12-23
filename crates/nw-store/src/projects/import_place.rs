//! Stage one verified asset with the exact SourceBinding consumed by its new clip.
use super::*;
use nw_domain::{mux::StreamKind, records::Asset};

pub(super) fn stage_asset(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    rows: &mut BTreeMap<String, Option<Vec<u8>>>,
    changes: &BTreeMap<EntityId, EntityPair>,
    created: &Value,
    principal: &str,
    asset: Asset,
) -> Result<()> {
    domain::validate_id(&asset.id)?;
    if asset.creator != principal
        || created["asset_id"] != asset.id
        || !std::path::Path::new(&asset.identity.path).is_absolute()
        || asset.source_object.is_none()
    {
        return Err(domain::invalid(
            "Imported asset differs from the authenticated placement",
        ));
    }
    let source_id = EntityId::parse(
        created["source_id"]
            .as_str()
            .ok_or_else(|| domain::invalid("Imported source identity is required"))?,
    )?;
    let [clip_id] = created["clip_ids"]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| domain::invalid("Import must create one clip"))?
    else {
        return Err(domain::invalid("Import must create one clip"));
    };
    let clip_id = EntityId::parse(
        clip_id
            .as_str()
            .ok_or_else(|| domain::invalid("Imported clip identity is required"))?,
    )?;
    let Some((None, Some(source))) = changes.get(&source_id) else {
        return Err(domain::invalid(
            "Imported source must be created in the same edit",
        ));
    };
    let Some((None, Some(clip))) = changes.get(&clip_id) else {
        return Err(domain::invalid(
            "Imported clip must be created in the same edit",
        ));
    };
    let clip: Clip = clip.payload("clip")?;
    let SourceBinding::Registered {
        asset_id,
        content_sha256,
        probe_sha256,
        stream_index,
        media_kind,
        scene_range: None,
        source_clock,
        ..
    } = source.payload("source_binding")?
    else {
        return Err(domain::invalid(
            "Imported source must bind an exact physical stream",
        ));
    };
    let stream_matches = asset.probe.streams.iter().any(|stream| {
        stream.index == stream_index
            && match stream.kind {
                StreamKind::Video => media_kind == TrackKind::Video && !stream.attached_picture(),
                StreamKind::Audio => media_kind == TrackKind::Audio,
                _ => false,
            }
    });
    if clip.source_id != source_id
        || asset_id != asset.id
        || content_sha256 != asset.identity.sha256
        || probe_sha256 != domain::hash(&serde_json::to_vec(&asset.probe).map_err(storage)?)
        || !stream_matches
    {
        return Err(domain::invalid(
            "Imported asset bytes, probe or placement stream differ",
        ));
    }

    if let Some(clock) = source_clock {
        use nw_domain::projects::source_clock::Axis;
        if clock
            != nw_domain::media::registered_source_clock(&asset, stream_index, Axis::AssetRelative)?
        {
            return Err(domain::invalid(
                "Imported source clock differs from its physical probe",
            ));
        }
        clock.relative_window(clip.source_range)?;
    }

    let asset_key = format!("asset/{}", asset.id);
    if table.get(asset_key.as_str()).map_err(storage)?.is_some() {
        return Err(DomainError::new(
            "OBJECT_CONFLICT",
            "Imported asset ID already exists",
        ));
    }
    let grant_key = format!(
        "managed-read/{}/{}",
        domain::hash(asset.identity.path.as_bytes()),
        principal
    );
    rows.insert(asset_key, Some(encode(&asset)?));
    rows.insert(grant_key, Some(encode(&true)?));
    Ok(())
}
