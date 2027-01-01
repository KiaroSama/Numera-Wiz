//! Handlers for `masks.*`, `multicam.*`, `previews.*`, and `proxies.*` mandate operations.

use super::{
    EditorialVisualState, MaskRecord, MaskVertex, MulticamAngle, MulticamGroup, MulticamPass,
    PreviewCacheSpan, ProxyRecord, bump_revision, check_revision, next_id, ok_revision, opt_bool,
    opt_f64, opt_str, opt_u64, req_str, str_list,
};
use crate::{DomainError, Result};
use serde_json::{Value, json};

pub(super) fn handle(
    state: &mut EditorialVisualState,
    id: &str,
    params: &Value,
) -> Option<Result<Value>> {
    if !(id.starts_with("masks.")
        || id.starts_with("multicam.")
        || id.starts_with("previews.")
        || id.starts_with("proxies."))
    {
        return None;
    }
    Some(dispatch(state, id, params))
}

fn parse_vertices(params: &Value, start_seq: &mut u64) -> Vec<MaskVertex> {
    if let Some(arr) = params.get("vertices").and_then(Value::as_array) {
        let parsed: Vec<MaskVertex> = arr
            .iter()
            .filter_map(|item| {
                let x = item.get("x").and_then(Value::as_f64)?;
                let y = item.get("y").and_then(Value::as_f64)?;
                if !x.is_finite() || !y.is_finite() {
                    return None;
                }
                let id = item
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_else(|| {
                        let s = *start_seq;
                        *start_seq += 1;
                        format!("v-{s}")
                    });
                Some(MaskVertex { id, x, y })
            })
            .collect();
        if !parsed.is_empty() {
            return parsed;
        }
    }
    *start_seq = (*start_seq).max(5);
    vec![
        MaskVertex {
            id: "v-1".into(),
            x: 0.25,
            y: 0.25,
        },
        MaskVertex {
            id: "v-2".into(),
            x: 0.75,
            y: 0.25,
        },
        MaskVertex {
            id: "v-3".into(),
            x: 0.75,
            y: 0.75,
        },
        MaskVertex {
            id: "v-4".into(),
            x: 0.25,
            y: 0.75,
        },
    ]
}

fn dispatch(state: &mut EditorialVisualState, id: &str, params: &Value) -> Result<Value> {
    match id {
        "masks.add" => {
            check_revision(state, params)?;
            let mid = next_id(state, "mask");
            let mut vseq = 1u64;
            let vertices = parse_vertices(params, &mut vseq);
            let mask = MaskRecord {
                id: mid.clone(),
                target_id: opt_str(params, "target_effect_or_clip_id")
                    .unwrap_or("clip-1")
                    .to_owned(),
                shape: opt_str(params, "shape").unwrap_or("polygon").to_owned(),
                mode: opt_str(params, "mode").unwrap_or("add").to_owned(),
                feather: opt_f64(params, "feather", 0.0).clamp(0.0, 128.0),
                expansion: opt_f64(params, "expansion", 0.0).clamp(-256.0, 256.0),
                inverted: opt_bool(params, "inverted", false),
                vertices,
                roundness: 0.0,
                track_keyframes: Vec::new(),
            };
            state.masks.insert(mid, mask.clone());
            bump_revision(state);
            Ok(ok_revision(state, json!({"mask": mask})))
        }
        "masks.geometry.round" => {
            check_revision(state, params)?;
            let mid = req_str(params, "mask_id")?;
            let radius = opt_f64(params, "radius", 8.0).clamp(0.0, 512.0);
            let mask = state
                .masks
                .get_mut(&mid)
                .ok_or_else(DomainError::object_not_found)?;
            mask.roundness = radius;
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"mask_id": mid, "roundness": radius}),
            ))
        }
        "masks.list" => {
            let target = opt_str(params, "target_id");
            let masks: Vec<_> = state
                .masks
                .values()
                .filter(|m| target.is_none_or(|t| m.target_id == t))
                .collect();
            Ok(json!({"masks": masks}))
        }
        "masks.remove" => {
            check_revision(state, params)?;
            let mid = req_str(params, "mask_id")?;
            state
                .masks
                .remove(&mid)
                .ok_or_else(DomainError::object_not_found)?;
            bump_revision(state);
            Ok(ok_revision(state, json!({"removed_mask_id": mid})))
        }
        "masks.transform" => {
            check_revision(state, params)?;
            let ids = str_list(params, "mask_ids");
            let tf = params.get("transform").and_then(Value::as_object);
            let dx = tf
                .and_then(|o| o.get("dx"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let dy = tf
                .and_then(|o| o.get("dy"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let sx = tf
                .and_then(|o| o.get("sx"))
                .and_then(Value::as_f64)
                .unwrap_or(1.0);
            let sy = tf
                .and_then(|o| o.get("sy"))
                .and_then(Value::as_f64)
                .unwrap_or(1.0);
            for mid in &ids {
                if let Some(m) = state.masks.get_mut(mid) {
                    for v in &mut m.vertices {
                        v.x = v.x * sx + dx;
                        v.y = v.y * sy + dy;
                    }
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"transformed": ids, "dx": dx, "dy": dy}),
            ))
        }
        "masks.update" => {
            check_revision(state, params)?;
            let mid = req_str(params, "mask_id")?;
            let mask = state
                .masks
                .get_mut(&mid)
                .ok_or_else(DomainError::object_not_found)?;
            let patch = params.get("property_patch").and_then(Value::as_object);
            if let Some(p) = patch {
                if let Some(f) = p
                    .get("feather")
                    .and_then(Value::as_f64)
                    .filter(|v| v.is_finite())
                {
                    mask.feather = f.clamp(0.0, 128.0);
                }
                if let Some(e) = p
                    .get("expansion")
                    .and_then(Value::as_f64)
                    .filter(|v| v.is_finite())
                {
                    mask.expansion = e.clamp(-256.0, 256.0);
                }
                if let Some(inv) = p.get("inverted").and_then(Value::as_bool) {
                    mask.inverted = inv;
                }
                if let Some(mode) = p.get("mode").and_then(Value::as_str) {
                    mask.mode = mode.to_owned();
                }
            }
            let snapshot = mask.clone();
            bump_revision(state);
            Ok(ok_revision(state, json!({"mask": snapshot})))
        }
        "masks.vertices.add" => {
            check_revision(state, params)?;
            let mid = req_str(params, "mask_id")?;
            let pos = params.get("position").and_then(Value::as_object);
            let x = pos
                .and_then(|p| p.get("x"))
                .and_then(Value::as_f64)
                .unwrap_or(0.5);
            let y = pos
                .and_then(|p| p.get("y"))
                .and_then(Value::as_f64)
                .unwrap_or(0.5);
            if !state.masks.contains_key(&mid) {
                return Err(DomainError::object_not_found());
            }
            let mut vid = next_id(state, "v");
            while state.masks[&mid].vertices.iter().any(|v| v.id == vid) {
                vid = next_id(state, "v");
            }
            let mask = state
                .masks
                .get_mut(&mid)
                .ok_or_else(DomainError::object_not_found)?;
            let v = MaskVertex {
                id: vid.clone(),
                x,
                y,
            };
            mask.vertices.push(v.clone());
            bump_revision(state);
            Ok(ok_revision(state, json!({"mask_id": mid, "vertex": v})))
        }
        "masks.vertices.remove" => {
            check_revision(state, params)?;
            let mid = req_str(params, "mask_id")?;
            let vid = req_str(params, "vertex_id")?;
            let mask = state
                .masks
                .get_mut(&mid)
                .ok_or_else(DomainError::object_not_found)?;
            if mask.vertices.len() <= 3 {
                return Err(DomainError::new(
                    "VALIDATION_ERROR",
                    "A closed mask must retain at least 3 vertices",
                ));
            }
            let before = mask.vertices.len();
            mask.vertices.retain(|v| v.id != vid);
            if mask.vertices.len() == before {
                return Err(DomainError::object_not_found());
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"mask_id": mid, "removed_vertex_id": vid}),
            ))
        }
        "masks.vertices.update" => {
            check_revision(state, params)?;
            let mid = req_str(params, "mask_id")?;
            let vid = req_str(params, "vertex_id")?;
            let pos = params.get("position").and_then(Value::as_object);
            let x = pos
                .and_then(|p| p.get("x"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let y = pos
                .and_then(|p| p.get("y"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let mask = state
                .masks
                .get_mut(&mid)
                .ok_or_else(DomainError::object_not_found)?;
            let vertex = mask
                .vertices
                .iter_mut()
                .find(|v| v.id == vid)
                .ok_or_else(DomainError::object_not_found)?;
            vertex.x = x;
            vertex.y = y;
            let snapshot = vertex.clone();
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"mask_id": mid, "vertex": snapshot}),
            ))
        }
        "multicam.create" => {
            check_revision(state, params)?;
            let mcid = next_id(state, "mc");
            let assets = str_list(params, "asset_ids");
            let angles: Vec<MulticamAngle> = assets
                .iter()
                .enumerate()
                .map(|(i, aid)| MulticamAngle {
                    id: format!("angle-{}", i + 1),
                    name: format!("Camera {}", i + 1),
                    asset_id: aid.clone(),
                    offset: 0.0,
                    enabled: true,
                    order: i,
                })
                .collect();
            let active = angles.first().map(|a| a.id.clone());
            let group = MulticamGroup {
                id: mcid.clone(),
                name: opt_str(params, "name").unwrap_or("Multicam").to_owned(),
                sync_method: opt_str(params, "sync_method")
                    .unwrap_or("timecode")
                    .to_owned(),
                audio_policy: opt_str(params, "audio_policy")
                    .unwrap_or("fixed")
                    .to_owned(),
                active_angle_id: active,
                angles,
                flattened: false,
            };
            state.multicam_groups.insert(mcid, group.clone());
            bump_revision(state);
            Ok(ok_revision(state, json!({"multicam": group})))
        }
        "multicam.inspect" => {
            let mcid = req_str(params, "multicam_id")?;
            let group = state
                .multicam_groups
                .get(&mcid)
                .ok_or_else(DomainError::object_not_found)?;
            Ok(json!({"multicam": group}))
        }
        "multicam.angles.cut" => {
            check_revision(state, params)?;
            let cid = req_str(params, "clip_id")?;
            let angle_id = req_str(params, "angle_id")?;
            let at = opt_f64(params, "at", 0.0);
            if let Some(clip) = state.clips.get_mut(&cid) {
                clip.active_angle_id = Some(angle_id.clone());
            }
            if let Some(pid) = opt_str(params, "pass_id")
                && let Some(pass) = state.multicam_passes.get_mut(pid)
            {
                pass.decisions
                    .push(json!({"clip_id": cid, "angle_id": angle_id, "at": at}));
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"clip_id": cid, "angle_id": angle_id, "at": at}),
            ))
        }
        "multicam.angles.select" => {
            check_revision(state, params)?;
            let ids = str_list(params, "clip_ids");
            let angle_id = req_str(params, "angle_id")?;
            for cid in &ids {
                if let Some(c) = state.clips.get_mut(cid) {
                    c.active_angle_id = Some(angle_id.clone());
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"clip_ids": ids, "angle_id": angle_id}),
            ))
        }
        "multicam.audio_policy.update" => {
            check_revision(state, params)?;
            let mcid = req_str(params, "multicam_id")?;
            let mode = opt_str(params, "mode")
                .unwrap_or("follows_video")
                .to_owned();
            let group = state
                .multicam_groups
                .get_mut(&mcid)
                .ok_or_else(DomainError::object_not_found)?;
            group.audio_policy = mode.clone();
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"multicam_id": mcid, "audio_policy": mode}),
            ))
        }
        "multicam.cameras.update" => {
            check_revision(state, params)?;
            let mcid = req_str(params, "multicam_id")?;
            let group = state
                .multicam_groups
                .get_mut(&mcid)
                .ok_or_else(DomainError::object_not_found)?;
            if let Some(arr) = params.get("cameras").and_then(Value::as_array) {
                for patch in arr {
                    if let Some(aid) = patch.get("id").and_then(Value::as_str)
                        && let Some(cam) = group.angles.iter_mut().find(|a| a.id == aid)
                    {
                        if let Some(n) = patch.get("name").and_then(Value::as_str) {
                            cam.name = n.to_owned();
                        }
                        if let Some(en) = patch.get("enabled").and_then(Value::as_bool) {
                            cam.enabled = en;
                        }
                        if let Some(ord) = patch.get("order").and_then(Value::as_u64) {
                            cam.order = ord as usize;
                        }
                    }
                }
                group.angles.sort_by_key(|a| a.order);
            }
            let snapshot = group.clone();
            bump_revision(state);
            Ok(ok_revision(state, json!({"multicam": snapshot})))
        }
        "multicam.clips.update" => {
            check_revision(state, params)?;
            let ids = str_list(params, "clip_ids");
            let enabled = opt_bool(params, "enabled", true);
            for cid in &ids {
                if let Some(c) = state.clips.get_mut(cid) {
                    c.multicam_enabled = enabled;
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"clip_ids": ids, "multicam_enabled": enabled}),
            ))
        }
        "multicam.flatten" => {
            check_revision(state, params)?;
            let ids = str_list(params, "clip_ids");
            let mut flattened = Vec::new();
            for cid in &ids {
                if let Some(c) = state.clips.get_mut(cid) {
                    if let Some(mcid) = c.multicam_id.clone()
                        && let Some(group) = state.multicam_groups.get_mut(&mcid)
                    {
                        if let Some(active_id) = c
                            .active_angle_id
                            .as_deref()
                            .or(group.active_angle_id.as_deref())
                            && let Some(angle) = group.angles.iter().find(|a| a.id == active_id)
                        {
                            c.asset_id = angle.asset_id.clone();
                        }
                        group.flattened = true;
                    }
                    c.multicam_enabled = false;
                    flattened.push(cid.clone());
                }
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"flattened_clips": flattened})))
        }
        "multicam.record.start" => {
            let pid = opt_str(params, "pass_id")
                .map(str::to_owned)
                .unwrap_or_else(|| next_id(state, "mc-pass"));
            let pass = MulticamPass {
                id: pid.clone(),
                sequence_id: opt_str(params, "sequence_id").unwrap_or("seq-1").to_owned(),
                clip_ids: str_list(params, "clip_ids"),
                start_time: opt_f64(params, "start_time", 0.0).max(0.0),
                base_revision: state.revision,
                audio_policy: opt_str(params, "audio_policy")
                    .unwrap_or("fixed")
                    .to_owned(),
                decisions: Vec::new(),
                active: true,
            };
            state.multicam_passes.insert(pid, pass.clone());
            Ok(json!({"pass": pass}))
        }
        "multicam.record.stop" => {
            check_revision(state, params)?;
            let pid = req_str(params, "pass_id")?;
            let commit = opt_bool(params, "commit", true);
            let pass = state
                .multicam_passes
                .get_mut(&pid)
                .ok_or_else(DomainError::object_not_found)?;
            pass.active = false;
            let decisions = if commit {
                pass.decisions.clone()
            } else {
                Vec::new()
            };
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"pass_id": pid, "committed": commit, "decisions": decisions}),
            ))
        }
        "previews.cache.prune" => {
            let seq = opt_str(params, "sequence_id");
            let before = state.preview_cache.len();
            state.preview_cache.retain(|_, span| {
                if span.leased {
                    return true;
                }
                seq.is_some_and(|s| span.sequence_id != s)
            });
            let pruned = before.saturating_sub(state.preview_cache.len());
            bump_revision(state);
            Ok(ok_revision(state, json!({"pruned_spans": pruned})))
        }
        "previews.cache.status" => {
            let seq = opt_str(params, "sequence_id");
            let spans: Vec<_> = state
                .preview_cache
                .values()
                .filter(|s| seq.is_none_or(|id| s.sequence_id == id))
                .collect();
            Ok(json!({"spans": spans}))
        }
        "previews.multicam.request" => {
            let cams = str_list(params, "camera_ids_on_page");
            let cols = (cams.len().clamp(1, 16) as f64).sqrt().ceil() as u32;
            let rows = (cams.len().max(1) as u32).div_ceil(cols.max(1));
            Ok(json!({
                "sequence_id": opt_str(params, "sequence_id").unwrap_or("seq-1"),
                "time": opt_f64(params, "time", 0.0),
                "cols": cols,
                "rows": rows,
                "camera_ids": cams
            }))
        }
        "previews.render_plan" => {
            let sid = next_id(state, "cache");
            let span = PreviewCacheSpan {
                id: sid.clone(),
                sequence_id: opt_str(params, "sequence_id").unwrap_or("seq-1").to_owned(),
                start: opt_f64(params, "start", 0.0).max(0.0),
                end: opt_f64(params, "end", 10.0).max(0.1),
                kind: opt_str(params, "scope")
                    .unwrap_or("effects_in_range")
                    .to_owned(),
                leased: false,
            };
            state.preview_cache.insert(sid, span.clone());
            Ok(json!({"planned_span": span}))
        }
        "previews.settings.update" => {
            let phase = opt_str(params, "phase").unwrap_or("playback");
            let scale = opt_str(params, "scale").unwrap_or("1/2").to_owned();
            if phase == "paused" {
                state.preview_settings.paused_scale = scale;
            } else {
                state.preview_settings.playback_scale = scale;
            }
            state.preview_settings.max_width = opt_u64(
                params,
                "max_width",
                u64::from(state.preview_settings.max_width),
            ) as u32;
            state.preview_settings.max_height = opt_u64(
                params,
                "max_height",
                u64::from(state.preview_settings.max_height),
            ) as u32;
            Ok(json!({"settings": state.preview_settings}))
        }
        "previews.source_policy.update" => {
            state.preview_settings.use_proxies = opt_bool(params, "use_proxies", false);
            Ok(
                json!({"use_proxies": state.preview_settings.use_proxies, "export_uses_originals": true}),
            )
        }
        "previews.transport.update" => {
            state.preview_settings.source_playing = opt_bool(params, "desired_playing", false);
            state.preview_settings.generation = state.preview_settings.generation.saturating_add(1);
            Ok(json!({
                "desired_playing": state.preview_settings.source_playing,
                "generation": state.preview_settings.generation
            }))
        }
        "proxies.attach" => {
            check_revision(state, params)?;
            let pairs = params
                .get("asset_proxy_pairs")
                .and_then(Value::as_array)
                .ok_or_else(|| {
                    DomainError::new("VALIDATION_ERROR", "Expected an array of asset/proxy pairs")
                        .field("asset_proxy_pairs")
                })?;
            let mut records = Vec::with_capacity(pairs.len());
            for p in pairs {
                let aid = req_str(p, "asset_id")?;
                let proxy_path = p
                    .get("proxy_path")
                    .and_then(Value::as_str)
                    .filter(|path| !path.trim().is_empty())
                    .ok_or_else(|| {
                        DomainError::new("VALIDATION_ERROR", "Missing required field: proxy_path")
                            .field("proxy_path")
                    })?;
                if !state.assets.contains_key(&aid) {
                    return Err(DomainError::object_not_found().field("asset_id"));
                }
                records.push(ProxyRecord {
                    asset_id: aid,
                    proxy_path: proxy_path.to_owned(),
                    preset_id: p
                        .get("preset_id")
                        .and_then(Value::as_str)
                        .unwrap_or("h264_720p")
                        .to_owned(),
                    width: p.get("width").and_then(Value::as_u64).unwrap_or(1280) as u32,
                    height: p.get("height").and_then(Value::as_u64).unwrap_or(720) as u32,
                    attached: true,
                });
            }
            let mut attached = Vec::new();
            for rec in records {
                let aid = rec.asset_id.clone();
                if let Some(asset) = state.assets.get_mut(&aid) {
                    asset.proxy_id = Some(rec.proxy_path.clone());
                }
                state.proxies.insert(aid.clone(), rec);
                attached.push(aid);
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"attached": attached})))
        }
        "proxies.create_plan" => {
            let assets = str_list(params, "asset_ids");
            let preset = opt_str(params, "preset_id").unwrap_or("h264_720p");
            Ok(json!({
                "asset_ids": assets,
                "preset_id": preset,
                "ffmpeg_filter": "scale=w=1280:h=720:flags=fast_bilinear",
                "attach_on_completion": opt_bool(params, "attach_on_completion", true)
            }))
        }
        "proxies.detach" => {
            check_revision(state, params)?;
            let ids = str_list(params, "asset_ids");
            let mut detached = Vec::new();
            for aid in ids {
                if state.proxies.remove(&aid).is_some() {
                    if let Some(asset) = state.assets.get_mut(&aid) {
                        asset.proxy_id = None;
                    }
                    detached.push(aid);
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"detached": detached, "files_deleted": 0}),
            ))
        }
        _ => Err(DomainError::new(
            "UNKNOWN_COMMAND",
            format!("Unhandled op: {id}"),
        )),
    }
}
