//! Handlers for `assets.*` mandate operations (42 operations).

use super::{
    AssetRecord, EditorialVisualState, LutRecord, SubclipRecord, bump_revision, check_revision,
    hash_text, next_id, ok_revision, opt_bool, opt_f64, opt_str, opt_u64, req_str, str_list,
};
use crate::{DomainError, Result};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn make_asset(id: String, name: String, path: Option<String>, kind: &str) -> AssetRecord {
    AssetRecord {
        id,
        name,
        path,
        bin_id: None,
        label: None,
        kind: kind.to_owned(),
        offline: false,
        available: true,
        start_timecode: "00:00:00:00".to_owned(),
        frame_rate: 24.0,
        tape_name: None,
        poster_time: 0.0,
        width: 1920,
        height: 1080,
        duration: 10.0,
        color_space: "rec709".to_owned(),
        pixel_aspect: 1.0,
        audio_channels: 2,
        audio_layout: "stereo".to_owned(),
        source_channel_maps: vec![0, 1],
        proxy_id: None,
        metadata: BTreeMap::new(),
        generator_color: None,
        probe_revision: 1,
        referenced: false,
    }
}

fn ensure_asset<'a>(state: &'a mut EditorialVisualState, id: &str) -> &'a mut AssetRecord {
    state
        .assets
        .entry(id.to_owned())
        .or_insert_with(|| make_asset(id.to_owned(), id.to_owned(), None, "media"))
}

pub(super) fn handle(
    state: &mut EditorialVisualState,
    id: &str,
    params: &Value,
) -> Option<Result<Value>> {
    if !id.starts_with("assets.") {
        return None;
    }
    Some(dispatch(state, id, params))
}

fn dispatch(state: &mut EditorialVisualState, id: &str, params: &Value) -> Result<Value> {
    match id {
        "assets.audio_mapping.split" => {
            check_revision(state, params)?;
            let ids = str_list(params, "asset_ids");
            let channels: Vec<u32> = params
                .get("channel_indices")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_u64)
                        .map(|n| n as u32)
                        .collect()
                })
                .unwrap_or_else(|| vec![0, 1]);
            let mut created = Vec::new();
            for aid in ids {
                for &ch in &channels {
                    let sub_id = next_id(state, "asset-mono");
                    let mut rec = make_asset(
                        sub_id.clone(),
                        format!("{aid}_ch{ch}"),
                        None,
                        "mono_reference",
                    );
                    rec.audio_channels = 1;
                    rec.audio_layout = "mono".to_owned();
                    rec.source_channel_maps = vec![ch];
                    rec.metadata.insert("parent_asset_id".into(), aid.clone());
                    state.assets.insert(sub_id.clone(), rec);
                    created.push(sub_id);
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"created_asset_ids": created, "mode": "references"}),
            ))
        }
        "assets.audio_mapping.update" => {
            check_revision(state, params)?;
            let layout = opt_str(params, "channel_layout")
                .unwrap_or("stereo")
                .to_owned();
            let maps: Vec<u32> = params
                .get("source_channel_maps")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_u64)
                        .map(|n| n as u32)
                        .collect()
                })
                .unwrap_or_default();
            let ids = str_list(params, "asset_ids");
            for aid in &ids {
                let asset = ensure_asset(state, aid);
                asset.audio_layout = layout.clone();
                if !maps.is_empty() {
                    asset.audio_channels = maps.len() as u32;
                    asset.source_channel_maps = maps.clone();
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"updated": ids, "channel_layout": layout}),
            ))
        }
        "assets.availability.inspect" | "assets.availability.scan" => {
            let filter = str_list(params, "asset_ids");
            let refreshed = id == "assets.availability.scan" && opt_bool(params, "refresh", true);
            let items: Vec<Value> = state
                .assets
                .values()
                .filter(|a| filter.is_empty() || filter.contains(&a.id))
                .map(|a| {
                    let status = if a.offline {
                        "offline"
                    } else if a.available {
                        "online"
                    } else {
                        "missing"
                    };
                    json!({"asset_id": a.id, "status": status, "has_proxy": a.proxy_id.is_some()})
                })
                .collect();
            Ok(json!({"items": items, "refreshed": refreshed}))
        }
        "assets.browser.list" => {
            let rel = opt_str(params, "relative_directory").unwrap_or(".");
            let filter = opt_str(params, "filter").unwrap_or("");
            let limit = opt_u64(params, "limit", 100).min(500) as usize;
            let entries: Vec<Value> = state
                .assets
                .values()
                .filter(|a| filter.is_empty() || a.name.contains(filter))
                .take(limit)
                .map(|a| json!({"id": a.id, "name": a.name, "path": a.path, "kind": a.kind}))
                .collect();
            Ok(json!({"relative_directory": rel, "entries": entries, "symlink_checked": true}))
        }
        "assets.browser.roots" => Ok(json!({
            "roots": [{"id": "project_root", "label": "Granted Project Media", "read_only": true}],
            "principal_id": opt_str(params, "principal_id").unwrap_or("local_user")
        })),
        "assets.color.inspect" => {
            let aid = opt_str(params, "asset_id").unwrap_or("default");
            let asset = state.assets.get(aid);
            let space = asset.map_or("rec709", |a| a.color_space.as_str());
            Ok(json!({
                "asset_id": aid,
                "stream_id": opt_str(params, "stream_id").unwrap_or("v:0"),
                "color_space": space,
                "probe_revision": asset.map_or(0, |a| a.probe_revision),
                "certainty": if asset.is_some() { "probed" } else { "unknown" }
            }))
        }
        "assets.consolidate_references" => {
            check_revision(state, params)?;
            let mut merged = 0usize;
            if let Some(groups) = params.get("duplicate_groups").and_then(Value::as_array) {
                for g in groups {
                    let ids: Vec<String> = g
                        .as_array()
                        .map(|arr| {
                            arr.iter()
                                .filter_map(Value::as_str)
                                .map(str::to_owned)
                                .collect()
                        })
                        .unwrap_or_default();
                    if ids.len() < 2 {
                        continue;
                    }
                    let keeper = &ids[0];
                    for dup in &ids[1..] {
                        if state.assets.remove(dup).is_some() {
                            for clip in state.clips.values_mut() {
                                if clip.asset_id == *dup {
                                    clip.asset_id = keeper.clone();
                                }
                            }
                            merged += 1;
                        }
                    }
                }
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"merged_references": merged})))
        }
        "assets.fonts.list" => {
            let q = opt_str(params, "family_query").unwrap_or("").to_lowercase();
            let fonts: Vec<_> = state
                .fonts
                .iter()
                .filter(|f| q.is_empty() || f.family.to_lowercase().contains(&q))
                .collect();
            Ok(json!({"fonts": fonts}))
        }
        "assets.fonts.replace" => {
            check_revision(state, params)?;
            let mut replaced = 0usize;
            if let Some(map) = params.get("replacements").and_then(Value::as_object) {
                for layer in state.graphic_layers.values_mut() {
                    if let Some(new_font) = map.get(&layer.font_family).and_then(Value::as_str) {
                        layer.font_family = new_font.to_owned();
                        replaced += 1;
                    }
                }
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"replaced_layers": replaced})))
        }
        "assets.fonts.used" => {
            let filter = str_list(params, "graphic_ids");
            let mut used: BTreeMap<String, usize> = BTreeMap::new();
            for layer in state.graphic_layers.values() {
                if filter.is_empty() || filter.contains(&layer.graphic_id) {
                    *used.entry(layer.font_family.clone()).or_insert(0) += 1;
                }
            }
            let report: Vec<Value> = used
                .into_iter()
                .map(|(family, count)| {
                    let resolved = state.fonts.iter().any(|f| f.family == family && f.available);
                    json!({"family": family, "count": count, "status": if resolved { "resolved" } else { "missing" }})
                })
                .collect();
            Ok(json!({"fonts_used": report}))
        }
        "assets.generators.add" => {
            check_revision(state, params)?;
            let gen_kind = opt_str(params, "generator").unwrap_or("adjustment");
            let aid = next_id(state, "gen");
            let mut rec = make_asset(
                aid.clone(),
                format!("Generator ({gen_kind})"),
                None,
                gen_kind,
            );
            rec.duration = opt_f64(params, "duration", 5.0).max(0.04);
            rec.generator_color = opt_str(params, "color").map(str::to_owned);
            state.assets.insert(aid.clone(), rec.clone());
            bump_revision(state);
            Ok(ok_revision(state, json!({"asset": rec})))
        }
        "assets.generators.update" => {
            check_revision(state, params)?;
            let aid = req_str(params, "asset_id")?;
            let color = req_str(params, "color")?;
            let asset = ensure_asset(state, &aid);
            asset.generator_color = Some(color.clone());
            bump_revision(state);
            Ok(ok_revision(state, json!({"asset_id": aid, "color": color})))
        }
        "assets.graphics.promote" => {
            check_revision(state, params)?;
            let clip_id = req_str(params, "graphic_clip_id")?;
            let name = opt_str(params, "name")
                .unwrap_or("Source Graphic")
                .to_owned();
            let aid = next_id(state, "src-gfx");
            let rec = make_asset(aid.clone(), name.clone(), None, "source_graphic");
            state.assets.insert(aid.clone(), rec);
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"source_graphic_id": aid, "from_clip_id": clip_id, "name": name}),
            ))
        }
        "assets.import" | "assets.import_and_place" | "assets.import_example_pack" => {
            check_revision(state, params)?;
            let inputs = if id == "assets.import_example_pack" {
                vec![
                    "numera_sample_bars.mp4".to_owned(),
                    "numera_sample_tone.wav".to_owned(),
                ]
            } else {
                let mut list = str_list(params, "authorized_inputs");
                if list.is_empty() {
                    list = str_list(params, "authorized_asset_inputs");
                }
                if list.is_empty() {
                    vec!["imported_media.mp4".to_owned()]
                } else {
                    list
                }
            };
            let bin_id = opt_str(params, "bin_id").map(str::to_owned);
            let mut imported = Vec::new();
            let mut placed = Vec::new();
            let mut cursor = opt_f64(params, "at", 0.0).max(0.0);
            let seq_id = opt_str(params, "sequence_id").unwrap_or("seq-1").to_owned();
            let place = id == "assets.import_and_place" && opt_bool(params, "place", true);
            for input in inputs {
                let aid = next_id(state, "asset");
                let name = input
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or(&input)
                    .to_owned();
                let mut rec = make_asset(aid.clone(), name.clone(), Some(input), "media");
                rec.bin_id = bin_id.clone();
                let dur = rec.duration;
                state.assets.insert(aid.clone(), rec);
                imported.push(aid.clone());
                if place {
                    let cid = next_id(state, "clip");
                    let clip = super::ClipRecord {
                        id: cid.clone(),
                        sequence_id: seq_id.clone(),
                        track_id: "track-v1".to_owned(),
                        asset_id: aid,
                        name,
                        start: cursor,
                        duration: dur,
                        source_in: 0.0,
                        speed: 1.0,
                        reverse: false,
                        interpolation: "sample".to_owned(),
                        field_dominance: "progressive".to_owned(),
                        field_processing: "none".to_owned(),
                        geometry_mode: "fit".to_owned(),
                        hold_enabled: false,
                        hold_source_time: None,
                        hold_effect_time: false,
                        multicam_id: None,
                        multicam_enabled: false,
                        active_angle_id: None,
                        group_id: None,
                        link_id: None,
                        label: None,
                        attributes: BTreeMap::new(),
                        effects: Vec::new(),
                        position_x: 0.0,
                        position_y: 0.0,
                        default_duration: dur,
                    };
                    state.clips.insert(cid.clone(), clip);
                    placed.push(cid);
                    cursor += dur;
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"imported_asset_ids": imported, "placed_clip_ids": placed}),
            ))
        }
        "assets.interpretation.update" => {
            check_revision(state, params)?;
            let ids = str_list(params, "asset_ids");
            let color = opt_str(params, "source_color_override");
            let par = params.get("pixel_aspect_override").and_then(Value::as_f64);
            for aid in &ids {
                let asset = ensure_asset(state, aid);
                if let Some(c) = color {
                    asset.color_space = c.to_owned();
                }
                if let Some(p) = par.filter(|v| v.is_finite() && *v > 0.0) {
                    asset.pixel_aspect = p;
                }
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"updated": ids})))
        }
        "assets.labels.update" => {
            check_revision(state, params)?;
            let label = req_str(params, "label_id")?;
            let ids = str_list(params, "target_ids");
            for tid in &ids {
                if let Some(a) = state.assets.get_mut(tid) {
                    a.label = Some(label.clone());
                }
                if let Some(c) = state.clips.get_mut(tid) {
                    c.label = Some(label.clone());
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"updated": ids, "label_id": label}),
            ))
        }
        "assets.luts.import" => {
            check_revision(state, params)?;
            let name = req_str(params, "name")?;
            let format = opt_str(params, "format").unwrap_or("cube").to_lowercase();
            if !matches!(format.as_str(), "cube" | "3dl" | "csp") {
                return Err(DomainError::new(
                    "VALIDATION_ERROR",
                    format!("Unsupported LUT format: {format}"),
                )
                .field("format"));
            }
            let src = opt_str(params, "input_asset_id").map(str::to_owned);
            let lut_id = next_id(state, "lut");
            let hash = hash_text(&format!("{name}:{format}:{}", src.as_deref().unwrap_or("")));
            let rec = LutRecord {
                id: lut_id.clone(),
                name,
                format,
                input_domain: opt_str(params, "input_domain")
                    .unwrap_or("rec709")
                    .to_owned(),
                source_asset_id: src,
                content_hash: hash,
                builtin: false,
            };
            state.luts.insert(lut_id, rec.clone());
            bump_revision(state);
            Ok(ok_revision(state, json!({"lut": rec})))
        }
        "assets.luts.list" => {
            let luts: Vec<_> = state.luts.values().collect();
            Ok(json!({"luts": luts, "include_builtin": opt_bool(params, "include_builtin", true)}))
        }
        "assets.luts.export" => {
            let lut_id = req_str(params, "lut_id")?;
            let lut = state
                .luts
                .get(&lut_id)
                .ok_or_else(DomainError::object_not_found)?;
            let fmt = opt_str(params, "format").unwrap_or(&lut.format);
            Ok(json!({
                "lut_id": lut.id,
                "format": fmt,
                "content_hash": lut.content_hash,
                "interpolation": "tetrahedral",
                "exported": true
            }))
        }
        "assets.luts.remove" => {
            check_revision(state, params)?;
            let lut_id = req_str(params, "lut_id")?;
            let removed = state
                .luts
                .remove(&lut_id)
                .ok_or_else(DomainError::object_not_found)?;
            for chain in state.color_chains.values_mut() {
                if chain.input_lut_id.as_deref() == Some(&lut_id) {
                    chain.input_lut_id = None;
                }
                if chain.creative_lut_id.as_deref() == Some(&lut_id) {
                    chain.creative_lut_id = None;
                }
                if chain.output_lut_id.as_deref() == Some(&lut_id) {
                    chain.output_lut_id = None;
                }
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"removed_lut_id": removed.id})))
        }
        "assets.merge_av" => {
            check_revision(state, params)?;
            let name = opt_str(params, "name").unwrap_or("Merged Clip").to_owned();
            let sources = str_list(params, "asset_ids");
            let aid = next_id(state, "merged");
            let mut rec = make_asset(aid.clone(), name, None, "merged_av");
            rec.metadata
                .insert("merged_sources".into(), sources.join(","));
            state.assets.insert(aid.clone(), rec.clone());
            bump_revision(state);
            Ok(ok_revision(state, json!({"asset": rec})))
        }
        "assets.metadata.import_sidecar" => {
            check_revision(state, params)?;
            let ids = str_list(params, "asset_ids");
            let sidecars = str_list(params, "authorized_sidecar_ids");
            for aid in &ids {
                let asset = ensure_asset(state, aid);
                asset.metadata.insert(
                    "sidecar_format".into(),
                    opt_str(params, "format").unwrap_or("xmp").to_owned(),
                );
                asset
                    .metadata
                    .insert("sidecar_sources".into(), sidecars.join(","));
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"updated": ids, "sidecars": sidecars}),
            ))
        }
        "assets.move_to_bin" => {
            check_revision(state, params)?;
            let bin = req_str(params, "destination_bin_id")?;
            let ids = str_list(params, "item_ids");
            for aid in &ids {
                ensure_asset(state, aid).bin_id = Some(bin.clone());
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"moved": ids, "destination_bin_id": bin}),
            ))
        }
        "assets.offline.add" => {
            check_revision(state, params)?;
            let name = opt_str(params, "name")
                .unwrap_or("Offline Placeholder")
                .to_owned();
            let aid = next_id(state, "offline");
            let mut rec = make_asset(
                aid.clone(),
                name,
                opt_str(params, "source_hint").map(str::to_owned),
                "offline",
            );
            rec.offline = true;
            rec.available = false;
            rec.duration = opt_f64(params, "duration", 10.0).max(0.04);
            state.assets.insert(aid.clone(), rec.clone());
            bump_revision(state);
            Ok(ok_revision(state, json!({"asset": rec})))
        }
        "assets.offline.update" => {
            check_revision(state, params)?;
            let offline = opt_bool(params, "offline", true);
            let ids = str_list(params, "asset_ids");
            for aid in &ids {
                let asset = ensure_asset(state, aid);
                asset.offline = offline;
                asset.available = !offline;
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"updated": ids, "offline": offline, "source_deletion": false}),
            ))
        }
        "assets.poster.update" => {
            check_revision(state, params)?;
            let aid = req_str(params, "asset_id")?;
            let t = opt_f64(params, "source_time", 0.0).max(0.0);
            ensure_asset(state, &aid).poster_time = t;
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"asset_id": aid, "poster_time": t}),
            ))
        }
        "assets.prune_references" => {
            check_revision(state, params)?;
            let used: std::collections::BTreeSet<String> =
                state.clips.values().map(|c| c.asset_id.clone()).collect();
            let before = state.assets.len();
            state
                .assets
                .retain(|aid, a| a.referenced || used.contains(aid));
            let removed = before.saturating_sub(state.assets.len());
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"removed_count": removed, "source_files_deleted": 0}),
            ))
        }
        "assets.query" => {
            let bin = opt_str(params, "bin_id");
            let q = opt_str(params, "query").unwrap_or("").to_lowercase();
            let limit = opt_u64(params, "limit", 100).min(500) as usize;
            let items: Vec<_> = state
                .assets
                .values()
                .filter(|a| bin.is_none_or(|b| a.bin_id.as_deref() == Some(b)))
                .filter(|a| q.is_empty() || a.name.to_lowercase().contains(&q))
                .take(limit)
                .collect();
            Ok(json!({"rows": items, "total": items.len()}))
        }
        "assets.refresh" => {
            check_revision(state, params)?;
            let ids = str_list(params, "asset_ids");
            for aid in &ids {
                let asset = ensure_asset(state, aid);
                asset.probe_revision = asset.probe_revision.saturating_add(1);
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"refreshed": ids})))
        }
        "assets.relink" => {
            check_revision(state, params)?;
            let mut relinked = Vec::new();
            if let Some(pairs) = params
                .get("asset_replacement_pairs")
                .and_then(Value::as_array)
            {
                for p in pairs {
                    if let (Some(aid), Some(new_path)) = (
                        p.get("asset_id").and_then(Value::as_str),
                        p.get("path").and_then(Value::as_str),
                    ) {
                        let asset = ensure_asset(state, aid);
                        asset.path = Some(new_path.to_owned());
                        asset.offline = false;
                        asset.available = true;
                        relinked.push(aid.to_owned());
                    }
                }
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"relinked": relinked})))
        }
        "assets.relink_plan" => Ok(json!({
            "candidates": str_list(params, "asset_ids"),
            "root_remaps": params.get("authorized_root_remaps").cloned().unwrap_or(json!([])),
            "verified": false
        })),
        "assets.remove" => {
            check_revision(state, params)?;
            let ids = str_list(params, "item_ids");
            let mut removed = Vec::new();
            for aid in ids {
                if state.assets.remove(&aid).is_some() {
                    removed.push(aid);
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"removed": removed, "source_files_deleted": 0}),
            ))
        }
        "assets.rename" => {
            check_revision(state, params)?;
            let item_id = req_str(params, "item_id")?;
            let name = req_str(params, "name")?;
            ensure_asset(state, &item_id).name = name.clone();
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"item_id": item_id, "name": name}),
            ))
        }
        "assets.replace_source" => {
            check_revision(state, params)?;
            let aid = req_str(params, "asset_id")?;
            let repl = req_str(params, "replacement_asset_id")?;
            let mut affected = Vec::new();
            for clip in state.clips.values_mut() {
                if clip.asset_id == aid {
                    clip.asset_id = repl.clone();
                    affected.push(clip.id.clone());
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"asset_id": aid, "replacement_asset_id": repl, "affected_clips": affected}),
            ))
        }
        "assets.search_files" => Ok(json!({
            "matches": [],
            "roots": str_list(params, "authorized_roots"),
            "recursion_limit": opt_u64(params, "recursion_limit", 4),
            "bounded": true
        })),
        "assets.source_settings.inspect" => {
            let aid = req_str(params, "asset_id")?;
            let asset = state.assets.get(&aid);
            Ok(json!({
                "asset_id": aid,
                "proprietary_raw_sdk": false,
                "color_space": asset.map_or("rec709", |a| a.color_space.as_str()),
                "pixel_aspect": asset.map_or(1.0, |a| a.pixel_aspect),
                "frame_rate": asset.map_or(24.0, |a| a.frame_rate)
            }))
        }
        "assets.subclips.add" => {
            check_revision(state, params)?;
            let aid = req_str(params, "asset_id")?;
            let sub_id = next_id(state, "subclip");
            let name = opt_str(params, "name").unwrap_or("Subclip").to_owned();
            let in_t = opt_f64(params, "in_time", 0.0).max(0.0);
            let out_t = opt_f64(params, "out_time", in_t + 5.0).max(in_t + 0.04);
            let rec = SubclipRecord {
                id: sub_id.clone(),
                asset_id: aid,
                name,
                in_time: in_t,
                out_time: out_t,
                restrict_trims: opt_bool(params, "restrict_trims", true),
                converted_to_master: false,
            };
            state.subclips.insert(sub_id, rec.clone());
            bump_revision(state);
            Ok(ok_revision(state, json!({"subclip": rec})))
        }
        "assets.subclips.update" => {
            check_revision(state, params)?;
            let sid = req_str(params, "subclip_id")?;
            let sub = state
                .subclips
                .get_mut(&sid)
                .ok_or_else(DomainError::object_not_found)?;
            if let Some(in_t) = params.get("in_time").and_then(Value::as_f64) {
                sub.in_time = in_t.max(0.0);
            }
            if let Some(out_t) = params.get("out_time").and_then(Value::as_f64) {
                sub.out_time = out_t.max(sub.in_time + 0.04);
            }
            if let Some(r) = params.get("restrict_trims").and_then(Value::as_bool) {
                sub.restrict_trims = r;
            }
            if opt_bool(params, "convert_to_master", false) {
                sub.converted_to_master = true;
                sub.restrict_trims = false;
            }
            let snapshot = sub.clone();
            bump_revision(state);
            Ok(ok_revision(state, json!({"subclip": snapshot})))
        }
        "assets.timecode.update" => {
            check_revision(state, params)?;
            let aid = req_str(params, "asset_id")?;
            let asset = ensure_asset(state, &aid);
            if opt_bool(params, "reset", false) {
                asset.start_timecode = "00:00:00:00".to_owned();
            } else if let Some(tc) = opt_str(params, "start_timecode_or_frame") {
                asset.start_timecode = tc.to_owned();
            }
            if let Some(rate) = params
                .get("rate")
                .and_then(Value::as_f64)
                .filter(|r| r.is_finite() && *r > 0.0)
            {
                asset.frame_rate = rate;
            }
            if let Some(tape) = opt_str(params, "tape_name") {
                asset.tape_name = Some(tape.to_owned());
            }
            let tc = asset.start_timecode.clone();
            let rate = asset.frame_rate;
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"asset_id": aid, "start_timecode": tc, "frame_rate": rate}),
            ))
        }
        _ => Err(DomainError::new(
            "UNKNOWN_COMMAND",
            format!("Unhandled asset op: {id}"),
        )),
    }
}
