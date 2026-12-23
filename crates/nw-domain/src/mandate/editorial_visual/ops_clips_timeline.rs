//! Handlers for `clips.*` (23) and `timeline.*` (7) mandate operations.

use super::{
    ClipRecord, EditorialVisualState, bump_revision, check_revision, next_id, ok_revision,
    opt_bool, opt_f64, opt_str, req_str, str_list,
};
use crate::{DomainError, Result};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) fn handle(
    state: &mut EditorialVisualState,
    id: &str,
    params: &Value,
) -> Option<Result<Value>> {
    if !(id.starts_with("clips.") || id.starts_with("timeline.")) {
        return None;
    }
    Some(dispatch(state, id, params))
}

fn make_clip(
    id: String,
    seq_id: &str,
    track_id: &str,
    asset_id: &str,
    start: f64,
    dur: f64,
) -> ClipRecord {
    ClipRecord {
        id,
        sequence_id: seq_id.to_owned(),
        track_id: track_id.to_owned(),
        asset_id: asset_id.to_owned(),
        name: asset_id.to_owned(),
        start,
        duration: dur,
        source_in: 0.0,
        speed: 1.0,
        reverse: false,
        interpolation: "sample".into(),
        field_dominance: "progressive".into(),
        field_processing: "none".into(),
        geometry_mode: "fit".into(),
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
    }
}

fn dispatch(state: &mut EditorialVisualState, id: &str, params: &Value) -> Result<Value> {
    match id {
        "clips.attributes.apply" => {
            check_revision(state, params)?;
            let ids = str_list(params, "clip_ids");
            let mask = str_list(params, "attribute_mask");
            for cid in &ids {
                if let Some(c) = state.clips.get_mut(cid) {
                    for attr in &mask {
                        c.attributes.insert(attr.clone(), json!(true));
                    }
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"applied_to": ids, "attributes": mask}),
            ))
        }
        "clips.attributes.reset" => {
            check_revision(state, params)?;
            let ids = str_list(params, "clip_ids");
            let mask = str_list(params, "attribute_mask");
            for cid in &ids {
                if let Some(c) = state.clips.get_mut(cid) {
                    if mask.is_empty() {
                        c.attributes.clear();
                        c.effects.clear();
                    } else {
                        for k in &mask {
                            c.attributes.remove(k);
                        }
                    }
                }
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"reset": ids})))
        }
        "clips.copy" => {
            let cb_id = opt_str(params, "clipboard_id")
                .unwrap_or("default")
                .to_owned();
            let ids = str_list(params, "target_ids");
            let copied: Vec<ClipRecord> = ids
                .iter()
                .filter_map(|cid| state.clips.get(cid).cloned())
                .collect();
            let count = copied.len();
            state.clip_clipboard.insert(cb_id.clone(), copied);
            Ok(json!({"clipboard_id": cb_id, "count": count}))
        }
        "clips.cut" => {
            check_revision(state, params)?;
            let cb_id = opt_str(params, "clipboard_id")
                .unwrap_or("default")
                .to_owned();
            let ids = str_list(params, "target_ids");
            let mut copied = Vec::new();
            for cid in &ids {
                if let Some(c) = state.clips.remove(cid) {
                    copied.push(c);
                }
            }
            let count = copied.len();
            state.clip_clipboard.insert(cb_id.clone(), copied);
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"clipboard_id": cb_id, "cut_count": count}),
            ))
        }
        "clips.duplicate" => {
            check_revision(state, params)?;
            let ids = str_list(params, "target_ids");
            let mut created = Vec::new();
            for cid in ids {
                if let Some(src) = state.clips.get(&cid).cloned() {
                    let nid = next_id(state, "clip");
                    let mut dup = src;
                    dup.id = nid.clone();
                    dup.start += dup.duration;
                    state.clips.insert(nid.clone(), dup);
                    created.push(nid);
                }
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"duplicated_clip_ids": created})))
        }
        "clips.paste" => {
            check_revision(state, params)?;
            let cb_id = opt_str(params, "clipboard_id").unwrap_or("default");
            let items = state.clip_clipboard.get(cb_id).cloned().unwrap_or_default();
            let mut cursor = opt_f64(params, "at", 0.0).max(0.0);
            let seq_id = opt_str(params, "sequence_id").unwrap_or("seq-1");
            let mut pasted = Vec::new();
            for mut item in items {
                let nid = next_id(state, "clip");
                item.id = nid.clone();
                item.sequence_id = seq_id.to_owned();
                item.start = cursor;
                cursor += item.duration;
                state.clips.insert(nid.clone(), item);
                pasted.push(nid);
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"pasted_clip_ids": pasted})))
        }
        "clips.duration.reset" => {
            check_revision(state, params)?;
            let ids = str_list(params, "graphic_clip_ids");
            let fallback = opt_f64(params, "source_default_duration", 5.0).max(0.04);
            for cid in &ids {
                if let Some(c) = state.clips.get_mut(cid) {
                    c.duration = if c.default_duration > 0.0 {
                        c.default_duration
                    } else {
                        fallback
                    };
                }
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"reset": ids})))
        }
        "clips.extend_nearest_edit" | "clips.trim_to_time" => {
            check_revision(state, params)?;
            let target_time = opt_f64(params, "time", opt_f64(params, "at", 0.0)).max(0.0);
            let ids = str_list(params, "edit_points");
            let mut modified = Vec::new();
            for cid in &ids {
                if let Some(c) = state.clips.get_mut(cid)
                    && target_time > c.start
                {
                    c.duration = target_time - c.start;
                    modified.push(cid.clone());
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"modified": modified, "target_time": target_time}),
            ))
        }
        "clips.fields.update" => {
            check_revision(state, params)?;
            let dom = opt_str(params, "dominance")
                .unwrap_or("progressive")
                .to_owned();
            let proc = opt_str(params, "processing").unwrap_or("none").to_owned();
            let ids = str_list(params, "clip_ids");
            for cid in &ids {
                if let Some(c) = state.clips.get_mut(cid) {
                    c.field_dominance = dom.clone();
                    c.field_processing = proc.clone();
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"updated": ids, "dominance": dom, "processing": proc}),
            ))
        }
        "clips.geometry.update" => {
            check_revision(state, params)?;
            let mode = opt_str(params, "mode").unwrap_or("fit").to_owned();
            let ids = str_list(params, "clip_ids");
            for cid in &ids {
                if let Some(c) = state.clips.get_mut(cid) {
                    c.geometry_mode = mode.clone();
                }
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"updated": ids, "mode": mode})))
        }
        "clips.groups.update" => {
            check_revision(state, params)?;
            let ids = str_list(params, "clip_ids");
            let grouped = opt_bool(params, "grouped", true);
            let gid = if grouped {
                let g = next_id(state, "group");
                state.clip_groups.insert(g.clone(), ids.clone());
                Some(g)
            } else {
                None
            };
            for cid in &ids {
                if let Some(c) = state.clips.get_mut(cid) {
                    c.group_id = gid.clone();
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"group_id": gid, "clip_ids": ids, "grouped": grouped}),
            ))
        }
        "clips.hold" => {
            check_revision(state, params)?;
            let enabled = opt_bool(params, "enabled", true);
            let source_time = params.get("source_time").and_then(Value::as_f64);
            let hold_fx = opt_bool(params, "hold_effect_time", false);
            let ids = str_list(params, "clip_ids");
            for cid in &ids {
                if let Some(c) = state.clips.get_mut(cid) {
                    c.hold_enabled = enabled;
                    c.hold_source_time = source_time;
                    c.hold_effect_time = hold_fx;
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"updated": ids, "hold_enabled": enabled}),
            ))
        }
        "clips.insert_hold" => {
            check_revision(state, params)?;
            let cid = req_str(params, "clip_id")?;
            let at = opt_f64(params, "at", 0.0).max(0.0);
            let dur = opt_f64(params, "duration", 2.0).max(0.04);
            let base = state
                .clips
                .get(&cid)
                .ok_or_else(DomainError::object_not_found)?
                .clone();
            let hid = next_id(state, "clip-hold");
            let mut hold = base;
            hold.id = hid.clone();
            hold.start = at;
            hold.duration = dur;
            hold.hold_enabled = true;
            hold.hold_source_time = Some(at);
            state.clips.insert(hid.clone(), hold);
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"hold_clip_id": hid, "duration": dur}),
            ))
        }
        "clips.interpolation.update" => {
            check_revision(state, params)?;
            let mode = opt_str(params, "mode").unwrap_or("sample").to_owned();
            let ids = str_list(params, "clip_ids");
            for cid in &ids {
                if let Some(c) = state.clips.get_mut(cid) {
                    c.interpolation = mode.clone();
                }
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"updated": ids, "mode": mode})))
        }
        "clips.join_through_edits" => {
            check_revision(state, params)?;
            let mut joined = 0usize;
            if let Some(pairs) = params.get("adjacent_clip_pairs").and_then(Value::as_array) {
                for pair in pairs {
                    if let (Some(left_id), Some(right_id)) = (
                        pair.get(0).and_then(Value::as_str),
                        pair.get(1).and_then(Value::as_str),
                    ) && let Some(right) = state.clips.get(right_id).cloned()
                        && let Some(left) = state.clips.get_mut(left_id)
                        && left.asset_id == right.asset_id
                        && (left.speed - right.speed).abs() < 1e-6
                    {
                        left.duration += right.duration;
                        state.clips.remove(right_id);
                        joined += 1;
                    }
                }
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"joined": joined})))
        }
        "clips.links.update" => {
            check_revision(state, params)?;
            let ids = str_list(params, "clip_ids");
            let linked = opt_bool(params, "linked", true);
            let lid = if linked {
                let l = next_id(state, "link");
                state.clip_links.insert(l.clone(), ids.clone());
                Some(l)
            } else {
                None
            };
            for cid in &ids {
                if let Some(c) = state.clips.get_mut(cid) {
                    c.link_id = lid.clone();
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"link_id": lid, "clip_ids": ids, "linked": linked}),
            ))
        }
        "clips.move_tracks" => {
            check_revision(state, params)?;
            let ids = str_list(params, "clip_ids");
            let dir = opt_str(params, "visual_direction").unwrap_or("up");
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"moved": ids, "direction": dir, "boundary_policy": "keep"}),
            ))
        }
        "clips.rate_stretch" | "clips.retime" => {
            check_revision(state, params)?;
            let ids = str_list(params, "clip_ids");
            let new_dur = params
                .get("new_duration")
                .and_then(Value::as_f64)
                .filter(|d| *d > 0.0);
            let speed = params
                .get("speed_or_duration")
                .and_then(Value::as_f64)
                .filter(|s| *s > 0.0);
            let reverse = opt_str(params, "direction") == Some("reverse");
            for cid in &ids {
                if let Some(c) = state.clips.get_mut(cid) {
                    if let Some(d) = new_dur {
                        let factor = c.duration / d;
                        c.speed = (c.speed * factor).clamp(0.05, 100.0);
                        c.duration = d;
                    } else if let Some(s) = speed {
                        let ratio = c.speed / s;
                        c.speed = s.clamp(0.05, 100.0);
                        c.duration = (c.duration * ratio).max(0.04);
                    }
                    c.reverse = reverse;
                }
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"retimed": ids})))
        }
        "clips.replace_source" => {
            check_revision(state, params)?;
            let new_aid = req_str(params, "new_asset_id")?;
            let ids = str_list(params, "clip_ids");
            for cid in &ids {
                if let Some(c) = state.clips.get_mut(cid) {
                    c.asset_id = new_aid.clone();
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"updated": ids, "new_asset_id": new_aid}),
            ))
        }
        "clips.synchronize" => {
            check_revision(state, params)?;
            let ids = str_list(params, "clip_ids");
            let ref_id = opt_str(params, "reference_clip").unwrap_or("");
            let target_start = state.clips.get(ref_id).map_or(0.0, |c| c.start);
            for cid in &ids {
                if cid != ref_id
                    && let Some(c) = state.clips.get_mut(cid)
                {
                    c.start = target_start;
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"synchronized": ids, "reference_start": target_start}),
            ))
        }
        "clips.update" => {
            check_revision(state, params)?;
            let tid = req_str(params, "clip_or_asset_id")?;
            let name = req_str(params, "name")?;
            if let Some(c) = state.clips.get_mut(&tid) {
                c.name = name.clone();
            } else if let Some(a) = state.assets.get_mut(&tid) {
                a.name = name.clone();
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"id": tid, "name": name})))
        }
        "timeline.assemble" => {
            check_revision(state, params)?;
            let assets = str_list(params, "asset_ids");
            let seq_id = opt_str(params, "sequence_id").unwrap_or("seq-1");
            let mut cursor = opt_f64(params, "at", 0.0).max(0.0);
            let still_dur = opt_f64(params, "still_duration", 5.0).max(0.04);
            let mut created = Vec::new();
            for aid in assets {
                let dur = state.assets.get(&aid).map_or(still_dur, |a| a.duration);
                let cid = next_id(state, "clip");
                state.clips.insert(
                    cid.clone(),
                    make_clip(cid.clone(), seq_id, "track-v1", &aid, cursor, dur),
                );
                created.push(cid);
                cursor += dur;
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"assembled_clips": created, "collisions": []}),
            ))
        }
        "timeline.close_gaps" => {
            check_revision(state, params)?;
            let seq_id = opt_str(params, "sequence_id").unwrap_or("seq-1");
            let mut track_clips: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for c in state.clips.values().filter(|c| c.sequence_id == seq_id) {
                track_clips
                    .entry(c.track_id.clone())
                    .or_default()
                    .push(c.id.clone());
            }
            let mut closed = 0usize;
            for mut ids in track_clips.into_values() {
                ids.sort_by(|a, b| state.clips[a].start.total_cmp(&state.clips[b].start));
                let mut cursor = 0.0;
                for cid in ids {
                    if let Some(c) = state.clips.get_mut(&cid) {
                        if (c.start - cursor).abs() > 1e-4 {
                            c.start = cursor;
                            closed += 1;
                        }
                        cursor = c.start + c.duration;
                    }
                }
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"closed_gaps": closed})))
        }
        "timeline.match_frame" => {
            let cid = req_str(params, "clip_id")?;
            let seq_t = opt_f64(params, "sequence_time", 0.0);
            let clip = state
                .clips
                .get(&cid)
                .ok_or_else(DomainError::object_not_found)?;
            let source_time = clip.source_in + (seq_t - clip.start).max(0.0) * clip.speed;
            Ok(json!({"asset_id": clip.asset_id, "source_time": source_time, "clip_id": cid}))
        }
        "timeline.remove" => {
            check_revision(state, params)?;
            let ids = str_list(params, "target_ids");
            let mut removed = Vec::new();
            for tid in ids {
                if state.clips.remove(&tid).is_some()
                    || state.transitions.remove(&tid).is_some()
                    || state.markers.remove(&tid).is_some()
                {
                    removed.push(tid);
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"removed": removed, "ripple": opt_bool(params, "ripple", false)}),
            ))
        }
        "timeline.remove_range" => {
            check_revision(state, params)?;
            let start = opt_f64(params, "start", 0.0);
            let end = opt_f64(params, "end", start);
            let before = state.clips.len();
            state
                .clips
                .retain(|_, c| c.start + c.duration <= start || c.start >= end);
            let removed = before.saturating_sub(state.clips.len());
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"removed_clips": removed, "ripple": opt_bool(params, "ripple", false)}),
            ))
        }
        "timeline.reverse_match_frame" => {
            let aid = req_str(params, "asset_id")?;
            let src_t = opt_f64(params, "source_time", 0.0);
            let matches: Vec<Value> = state
                .clips
                .values()
                .filter(|c| c.asset_id == aid)
                .filter(|c| src_t >= c.source_in && src_t <= c.source_in + c.duration * c.speed)
                .map(|c| {
                    let seq_t = c.start + (src_t - c.source_in) / c.speed.max(0.01);
                    json!({"clip_id": c.id, "sequence_id": c.sequence_id, "sequence_time": seq_t})
                })
                .collect();
            Ok(json!({"asset_id": aid, "source_time": src_t, "matches": matches}))
        }
        "timeline.through_edits.list" => {
            let seq_id = opt_str(params, "sequence_id").unwrap_or("seq-1");
            let mut by_track: BTreeMap<String, Vec<&ClipRecord>> = BTreeMap::new();
            for c in state.clips.values().filter(|c| c.sequence_id == seq_id) {
                by_track.entry(c.track_id.clone()).or_default().push(c);
            }
            let mut edits = Vec::new();
            for (tid, mut list) in by_track {
                list.sort_by(|a, b| a.start.total_cmp(&b.start));
                for pair in list.windows(2) {
                    let (a, b) = (pair[0], pair[1]);
                    let contiguous = ((a.start + a.duration) - b.start).abs() < 1e-3;
                    if contiguous && a.asset_id == b.asset_id {
                        edits.push(json!({
                            "track_id": tid,
                            "left_clip_id": a.id,
                            "right_clip_id": b.id,
                            "at": b.start,
                            "joinable": (a.speed - b.speed).abs() < 1e-6
                        }));
                    }
                }
            }
            Ok(json!({"through_edits": edits}))
        }
        _ => Err(DomainError::new(
            "UNKNOWN_COMMAND",
            format!("Unhandled op: {id}"),
        )),
    }
}
