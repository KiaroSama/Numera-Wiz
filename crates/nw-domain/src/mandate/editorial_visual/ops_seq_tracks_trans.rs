//! Handlers for `sequences.*` (7), `tracks.*` (3), and `transitions.*` (5) mandate operations.

use super::{
    DefaultTransition, EditorialVisualState, SequenceRecord, TrackRecord, TransitionRecord,
    bump_revision, check_revision, next_id, ok_revision, opt_bool, opt_f64, opt_str, opt_u64,
    req_str, str_list,
};
use crate::{DomainError, Result};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) fn handle(
    state: &mut EditorialVisualState,
    id: &str,
    params: &Value,
) -> Option<Result<Value>> {
    if !(id.starts_with("sequences.")
        || id.starts_with("tracks.")
        || id.starts_with("transitions."))
    {
        return None;
    }
    Some(dispatch(state, id, params))
}

fn ensure_sequence<'a>(state: &'a mut EditorialVisualState, id: &str) -> &'a mut SequenceRecord {
    state
        .sequences
        .entry(id.to_owned())
        .or_insert_with(|| SequenceRecord {
            id: id.to_owned(),
            name: id.to_owned(),
            width: 1920,
            height: 1080,
            frame_rate: 24.0,
            sample_rate: 48_000,
            working_space: "rec709".into(),
            tone_map: "none".into(),
            output_policy: "match_working".into(),
            ripple_markers: true,
            track_ids: Vec::new(),
            nested_from: Vec::new(),
        })
}

fn dispatch(state: &mut EditorialVisualState, id: &str, params: &Value) -> Result<Value> {
    match id {
        "sequences.color.update" => {
            check_revision(state, params)?;
            let sid = req_str(params, "sequence_id")?;
            let seq = ensure_sequence(state, &sid);
            if let Some(ws) = opt_str(params, "working_space") {
                seq.working_space = ws.to_owned();
            }
            if let Some(tm) = opt_str(params, "tone_map") {
                seq.tone_map = tm.to_owned();
            }
            if let Some(op) = opt_str(params, "output_policy") {
                seq.output_policy = op.to_owned();
            }
            let snapshot = seq.clone();
            bump_revision(state);
            Ok(ok_revision(state, json!({"sequence": snapshot})))
        }
        "sequences.create_from_assets" => {
            check_revision(state, params)?;
            let sid = next_id(state, "seq");
            let assets = str_list(params, "asset_ids");
            let first = assets.first().and_then(|aid| state.assets.get(aid));
            let seq = SequenceRecord {
                id: sid.clone(),
                name: opt_str(params, "name")
                    .unwrap_or("Sequence From Clip")
                    .to_owned(),
                width: first.map_or(1920, |a| a.width),
                height: first.map_or(1080, |a| a.height),
                frame_rate: first.map_or(24.0, |a| a.frame_rate),
                sample_rate: 48_000,
                working_space: first
                    .map_or("rec709", |a| a.color_space.as_str())
                    .to_owned(),
                tone_map: "none".into(),
                output_policy: "match_working".into(),
                ripple_markers: true,
                track_ids: Vec::new(),
                nested_from: Vec::new(),
            };
            state.sequences.insert(sid, seq.clone());
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"sequence": seq, "source_assets": assets}),
            ))
        }
        "sequences.edit_policy.update" => {
            check_revision(state, params)?;
            let sid = req_str(params, "sequence_id")?;
            let ripple = opt_bool(params, "ripple_markers", true);
            ensure_sequence(state, &sid).ripple_markers = ripple;
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"sequence_id": sid, "ripple_markers": ripple}),
            ))
        }
        "sequences.extract_subsequence" => {
            check_revision(state, params)?;
            let src_id = req_str(params, "sequence_id")?;
            let sid = next_id(state, "subseq");
            let base = ensure_sequence(state, &src_id).clone();
            let sub = SequenceRecord {
                id: sid.clone(),
                name: opt_str(params, "name").unwrap_or("Subsequence").to_owned(),
                nested_from: vec![src_id],
                ..base
            };
            state.sequences.insert(sid, sub.clone());
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"subsequence": sub, "source_removed": false}),
            ))
        }
        "sequences.nest" => {
            check_revision(state, params)?;
            let clip_ids = str_list(params, "clip_ids");
            let sid = next_id(state, "nest");
            let seq = SequenceRecord {
                id: sid.clone(),
                name: opt_str(params, "new_name")
                    .unwrap_or("Nested Sequence")
                    .to_owned(),
                width: 1920,
                height: 1080,
                frame_rate: 24.0,
                sample_rate: 48_000,
                working_space: "rec709".into(),
                tone_map: "none".into(),
                output_policy: "match_working".into(),
                ripple_markers: true,
                track_ids: Vec::new(),
                nested_from: clip_ids.clone(),
            };
            state.sequences.insert(sid, seq.clone());
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"nested_sequence": seq, "wrapped_clips": clip_ids}),
            ))
        }
        "sequences.simplify" => {
            check_revision(state, params)?;
            let src_id = req_str(params, "sequence_id")?;
            let sid = next_id(state, "seq-simple");
            let base = ensure_sequence(state, &src_id).clone();
            let simple = SequenceRecord {
                id: sid.clone(),
                name: opt_str(params, "new_name")
                    .unwrap_or("Simplified Sequence")
                    .to_owned(),
                nested_from: vec![src_id],
                ..base
            };
            state.sequences.insert(sid, simple.clone());
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"sequence": simple, "original_unchanged": true}),
            ))
        }
        "sequences.update" => {
            check_revision(state, params)?;
            let sid = req_str(params, "sequence_id")?;
            let seq = ensure_sequence(state, &sid);
            if let Some(patch) = params.get("settings_patch").and_then(Value::as_object) {
                if let Some(w) = patch.get("width").and_then(Value::as_u64) {
                    seq.width = w.clamp(16, 16_384) as u32;
                }
                if let Some(h) = patch.get("height").and_then(Value::as_u64) {
                    seq.height = h.clamp(16, 16_384) as u32;
                }
                if let Some(fps) = patch
                    .get("frame_rate")
                    .and_then(Value::as_f64)
                    .filter(|f| *f > 0.0)
                {
                    seq.frame_rate = fps;
                }
                if let Some(sr) = patch.get("sample_rate").and_then(Value::as_u64) {
                    seq.sample_rate = sr.clamp(8_000, 192_000) as u32;
                }
                if let Some(n) = patch.get("name").and_then(Value::as_str) {
                    seq.name = n.to_owned();
                }
            }
            let snapshot = seq.clone();
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"sequence": snapshot, "time_policy": "preserve_elapsed_time"}),
            ))
        }
        "tracks.add" => {
            check_revision(state, params)?;
            let sid = opt_str(params, "sequence_id").unwrap_or("seq-1").to_owned();
            let v_count = opt_u64(params, "video_count", 1).min(16);
            let a_count = opt_u64(params, "audio_count", 0).min(16);
            let mut added = Vec::new();
            for (kind, count, layout) in [("video", v_count, "rgba"), ("audio", a_count, "stereo")]
            {
                for _ in 0..count {
                    let tid = next_id(state, "track");
                    let idx = state.tracks.len();
                    let rec = TrackRecord {
                        id: tid.clone(),
                        sequence_id: sid.clone(),
                        kind: kind.to_owned(),
                        name: format!("{} {}", kind.to_uppercase(), idx + 1),
                        index: idx,
                        channel_layout: layout.to_owned(),
                        locked: false,
                        muted: false,
                        solo: false,
                        sync_lock: true,
                        enabled: true,
                        output_bus: "master".into(),
                    };
                    state.tracks.insert(tid.clone(), rec);
                    ensure_sequence(state, &sid).track_ids.push(tid.clone());
                    added.push(tid);
                }
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"added_track_ids": added})))
        }
        "tracks.remove" => {
            check_revision(state, params)?;
            let ids = str_list(params, "track_ids");
            let mut removed = Vec::new();
            for tid in ids {
                if state.tracks.remove(&tid).is_some() {
                    for seq in state.sequences.values_mut() {
                        seq.track_ids.retain(|t| t != &tid);
                    }
                    state.clips.retain(|_, c| c.track_id != tid);
                    removed.push(tid);
                }
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"removed_track_ids": removed})))
        }
        "tracks.update" => {
            check_revision(state, params)?;
            let ids = str_list(params, "track_ids");
            for tid in &ids {
                if let Some(t) = state.tracks.get_mut(tid) {
                    if let Some(v) = params.get("locked").and_then(Value::as_bool) {
                        t.locked = v;
                    }
                    if let Some(v) = params.get("muted").and_then(Value::as_bool) {
                        t.muted = v;
                    }
                    if let Some(v) = params.get("solo").and_then(Value::as_bool) {
                        t.solo = v;
                    }
                    if let Some(v) = params.get("sync_lock").and_then(Value::as_bool) {
                        t.sync_lock = v;
                    }
                    if let Some(n) = opt_str(params, "name") {
                        t.name = n.to_owned();
                    }
                }
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"updated_track_ids": ids})))
        }
        "transitions.add" => {
            check_revision(state, params)?;
            let tid = next_id(state, "trans");
            let rec = TransitionRecord {
                id: tid.clone(),
                sequence_id: opt_str(params, "sequence_id").unwrap_or("seq-1").to_owned(),
                media_kind: opt_str(params, "media_kind").unwrap_or("video").to_owned(),
                capability_id: opt_str(params, "capability_id")
                    .unwrap_or("nw.transition.cross_dissolve")
                    .to_owned(),
                left_clip_id: opt_str(params, "left_clip_id").map(str::to_owned),
                right_clip_id: opt_str(params, "right_clip_id").map(str::to_owned),
                duration: opt_f64(params, "duration", 1.0).max(0.04),
                alignment: opt_str(params, "alignment").unwrap_or("center").to_owned(),
                parameters: BTreeMap::new(),
            };
            state.transitions.insert(tid, rec.clone());
            bump_revision(state);
            Ok(ok_revision(state, json!({"transition": rec})))
        }
        "transitions.apply_defaults" => {
            check_revision(state, params)?;
            let kind = opt_str(params, "media_kind").unwrap_or("video");
            let def = state
                .default_transitions
                .get(kind)
                .cloned()
                .ok_or_else(DomainError::object_not_found)?;
            let edges = str_list(params, "clip_ids_or_edit_points");
            let mut applied = Vec::new();
            for edge in edges {
                let tid = next_id(state, "trans");
                let rec = TransitionRecord {
                    id: tid.clone(),
                    sequence_id: opt_str(params, "sequence_id").unwrap_or("seq-1").to_owned(),
                    media_kind: def.media_kind.clone(),
                    capability_id: def.capability_id.clone(),
                    left_clip_id: Some(edge),
                    right_clip_id: None,
                    duration: def.duration,
                    alignment: "center".into(),
                    parameters: def.parameters.clone(),
                };
                state.transitions.insert(tid.clone(), rec);
                applied.push(tid);
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"applied_transition_ids": applied}),
            ))
        }
        "transitions.defaults.update" => {
            check_revision(state, params)?;
            let kind = opt_str(params, "media_kind").unwrap_or("video").to_owned();
            let cap = req_str(params, "capability_id")?;
            if !cap.contains("transition") {
                return Err(DomainError::new(
                    "VALIDATION_ERROR",
                    "Default transition capability must be an admitted transition",
                )
                .field("capability_id"));
            }
            let def = DefaultTransition {
                media_kind: kind.clone(),
                capability_id: cap,
                duration: opt_f64(params, "duration", 1.0).max(0.04),
                parameters: BTreeMap::new(),
            };
            state.default_transitions.insert(kind, def.clone());
            bump_revision(state);
            Ok(ok_revision(state, json!({"default_transition": def})))
        }
        "transitions.remove" => {
            check_revision(state, params)?;
            let ids = str_list(params, "transition_ids");
            let mut removed = Vec::new();
            for tid in ids {
                if state.transitions.remove(&tid).is_some() {
                    removed.push(tid);
                }
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"removed": removed})))
        }
        "transitions.update" => {
            check_revision(state, params)?;
            let tid = req_str(params, "transition_id")?;
            let tr = state
                .transitions
                .get_mut(&tid)
                .ok_or_else(DomainError::object_not_found)?;
            if let Some(d) = params
                .get("duration")
                .and_then(Value::as_f64)
                .filter(|v| *v > 0.0)
            {
                tr.duration = d;
            }
            if let Some(a) = opt_str(params, "alignment") {
                tr.alignment = a.to_owned();
            }
            let snapshot = tr.clone();
            bump_revision(state);
            Ok(ok_revision(state, json!({"transition": snapshot})))
        }
        _ => Err(DomainError::new(
            "UNKNOWN_COMMAND",
            format!("Unhandled op: {id}"),
        )),
    }
}
