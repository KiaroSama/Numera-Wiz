//! Handlers for `analysis.*`, `capabilities.list`, `capture.*`, `color.*`,
//! `interchange.*`, `markers.*`, and `source_marks.*` mandate operations.

use super::{
    CaptureSession, ColorChain, EditorialVisualState, MarkerRecord, bump_revision, check_revision,
    csv_escape, next_id, ok_revision, opt_bool, opt_f64, opt_str, opt_u64, req_str, str_list,
};
use crate::{DomainError, Result};
use serde_json::{Value, json};

pub(super) fn handle(
    state: &mut EditorialVisualState,
    id: &str,
    params: &Value,
) -> Option<Result<Value>> {
    if !(id.starts_with("analysis.")
        || id == "capabilities.list"
        || id.starts_with("capture.")
        || id.starts_with("color.")
        || id.starts_with("interchange.")
        || id.starts_with("markers.")
        || id.starts_with("source_marks."))
    {
        return None;
    }
    Some(dispatch(state, id, params))
}

fn dispatch(state: &mut EditorialVisualState, id: &str, params: &Value) -> Result<Value> {
    match id {
        "analysis.audio.peak" => {
            let clip_ids = str_list(params, "clip_ids");
            Ok(json!({
                "clip_ids": clip_ids,
                "processing_scope": opt_str(params, "processing_scope").unwrap_or("post_fader"),
                "ffmpeg_filter": "astats=metadata=1:reset=0",
                "peak_dbfs": -1.0,
                "measured": false,
                "plan_only": true
            }))
        }
        "analysis.masks.track_plan" => {
            let mask_id = req_str(params, "mask_id")?;
            let step = opt_f64(params, "sampling_step", 1.0).max(0.04);
            Ok(json!({
                "mask_id": mask_id,
                "direction": opt_str(params, "direction").unwrap_or("forward"),
                "method": opt_str(params, "method").unwrap_or("roi_correlation"),
                "sampling_step": step,
                "proposed_keyframes": [],
                "review_required": true
            }))
        }
        "analysis.waveform.plan" => {
            let assets = str_list(params, "asset_ids");
            Ok(json!({
                "asset_ids": assets,
                "ffmpeg_filter": "showwavespic=s=1024x256:colors=0x22CC88:split_channels=0",
                "cache_policy": opt_str(params, "cache_policy").unwrap_or("reuse"),
                "paged": true
            }))
        }
        "capabilities.list" => {
            let query = opt_str(params, "query").unwrap_or("").to_lowercase();
            let items: Vec<Value> = crate::effect_catalog::catalog()
                .iter()
                .filter(|d| {
                    query.is_empty()
                        || d.capability_id.to_lowercase().contains(&query)
                        || d.label.to_lowercase().contains(&query)
                })
                .take(100)
                .map(|d| {
                    json!({
                        "capability_id": d.capability_id,
                        "label": d.label,
                        "domain": d.domain,
                        "disposition": d.disposition
                    })
                })
                .collect();
            Ok(
                json!({"category": opt_str(params, "category").unwrap_or("effects"), "items": items}),
            )
        }
        "capture.settings" => {
            let channel = u32::try_from(
                opt_u64(params, "channel", u64::from(state.capture_settings.channel)).max(1),
            )
            .map_err(|_| {
                DomainError::new("VALIDATION_ERROR", "Capture channel exceeds the supported range")
                    .field("channel")
            })?;
            if let Some(dev) = opt_str(params, "device_id") {
                state.capture_settings.device_id = dev.to_owned();
            }
            if let Some(name) = opt_str(params, "name") {
                state.capture_settings.name = name.to_owned();
            }
            if let Some(rate) = params.get("rate").and_then(Value::as_u64) {
                state.capture_settings.sample_rate = rate.clamp(8_000, 192_000) as u32;
            }
            state.capture_settings.channel = channel;
            state.capture_settings.preroll =
                opt_f64(params, "preroll", state.capture_settings.preroll).max(0.0);
            state.capture_settings.postroll =
                opt_f64(params, "postroll", state.capture_settings.postroll).max(0.0);
            if let Some(cue) = opt_str(params, "cue_policy") {
                state.capture_settings.cue_policy = cue.to_owned();
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"settings": state.capture_settings}),
            ))
        }
        "capture.start" => {
            let cid = next_id(state, "capture");
            let session = CaptureSession {
                id: cid.clone(),
                project_id: opt_str(params, "project_id")
                    .unwrap_or("default")
                    .to_owned(),
                sequence_id: opt_str(params, "sequence_id").unwrap_or("seq-1").to_owned(),
                track_id: opt_str(params, "track_id").unwrap_or("track-a1").to_owned(),
                record_point: opt_f64(params, "record_point", 0.0).max(0.0),
                preroll: opt_f64(params, "preroll", state.capture_settings.preroll).max(0.0),
                active: true,
                synced_offset: 0.0,
                stopped_at: None,
                committed_asset_id: None,
            };
            state.capture_sessions.insert(cid, session.clone());
            Ok(json!({"capture": session}))
        }
        "capture.synchronize" => {
            let cid = req_str(params, "capture_id")?;
            let actual = opt_f64(params, "actual_playback_start", 0.0);
            let session = state
                .capture_sessions
                .get_mut(&cid)
                .ok_or_else(DomainError::object_not_found)?;
            session.synced_offset = (actual - session.record_point).clamp(-5.0, 5.0);
            Ok(json!({"capture_id": cid, "synced_offset": session.synced_offset}))
        }
        "capture.stop" => {
            check_revision(state, params)?;
            let cid = req_str(params, "capture_id")?;
            let stop_time = opt_f64(params, "stop_time", 0.0).max(0.0);
            let commit = opt_bool(params, "commit", true);
            let exists = state.capture_sessions.contains_key(&cid);
            if !exists {
                return Err(DomainError::object_not_found());
            }
            let committed_asset = if commit {
                Some(next_id(state, "vo-take"))
            } else {
                None
            };
            if let Some(session) = state.capture_sessions.get_mut(&cid) {
                session.active = false;
                session.stopped_at = Some(stop_time);
                session.committed_asset_id = committed_asset.clone();
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({
                    "capture_id": cid,
                    "stopped_at": stop_time,
                    "committed": commit,
                    "asset_id": committed_asset
                }),
            ))
        }
        "color.chain.update" => {
            check_revision(state, params)?;
            let slot = opt_str(params, "slot").unwrap_or("input");
            let lut_id = opt_str(params, "lut_id_or_none")
                .filter(|v| !v.eq_ignore_ascii_case("none"))
                .map(str::to_owned);
            let domain = opt_str(params, "input_domain")
                .unwrap_or("rec709")
                .to_owned();
            let clips = str_list(params, "clip_ids");
            for cid in &clips {
                let chain = state
                    .color_chains
                    .entry(cid.clone())
                    .or_insert_with(|| ColorChain {
                        clip_id: cid.clone(),
                        input_lut_id: None,
                        creative_lut_id: None,
                        output_lut_id: None,
                        input_domain: domain.clone(),
                        exposure: 0.0,
                        contrast: 1.0,
                        saturation: 1.0,
                        temperature_kelvin: 6_500.0,
                    });
                chain.input_domain = domain.clone();
                match slot {
                    "creative" => chain.creative_lut_id = lut_id.clone(),
                    "output" => chain.output_lut_id = lut_id.clone(),
                    _ => chain.input_lut_id = lut_id.clone(),
                }
                if let Some(exp) = params.get("exposure").and_then(Value::as_f64) {
                    chain.exposure = exp.clamp(-4.0, 4.0);
                }
                if let Some(con) = params.get("contrast").and_then(Value::as_f64) {
                    chain.contrast = con.clamp(0.0, 4.0);
                }
                if let Some(sat) = params.get("saturation").and_then(Value::as_f64) {
                    chain.saturation = sat.clamp(0.0, 3.0);
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"updated_clips": clips, "slot": slot, "lut_id": lut_id}),
            ))
        }
        "color.match.plan" => {
            let cid = req_str(params, "clip_id")?;
            Ok(json!({
                "clip_id": cid,
                "reference": opt_str(params, "reference_asset_or_sequence_id").unwrap_or(""),
                "reference_time": opt_f64(params, "reference_time", 0.0),
                "method": opt_str(params, "method").unwrap_or("histogram_match"),
                "proposed": {"exposure": 0.0, "contrast": 1.0, "saturation": 1.0, "temperature_kelvin": 6500.0},
                "requires_apply": true
            }))
        }
        "color.spaces.list" => {
            let usage = opt_str(params, "usage");
            let profile = opt_str(params, "profile_id");
            let spaces: Vec<_> = state
                .color_spaces
                .iter()
                .filter(|s| usage.is_none_or(|u| s.usage == u))
                .filter(|s| profile.is_none_or(|p| s.id == p))
                .collect();
            Ok(json!({"spaces": spaces}))
        }
        "interchange.export" => Ok(json!({
            "sequence_id": opt_str(params, "sequence_id").unwrap_or("seq-1"),
            "format": opt_str(params, "format").unwrap_or("otio"),
            "subset_policy": opt_str(params, "subset_policy").unwrap_or("preserve_supported"),
            "clip_count": state.clips.len(),
            "planned": true
        })),
        "interchange.import" => {
            check_revision(state, params)?;
            let fmt = opt_str(params, "format").unwrap_or("aaf");
            let sid = next_id(state, "seq-imp");
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"imported_sequence_id": sid, "format": fmt, "atomic_merge": true}),
            ))
        }
        "markers.update" => {
            check_revision(state, params)?;
            let mid = opt_str(params, "marker_id")
                .map(str::to_owned)
                .unwrap_or_else(|| next_id(state, "marker"));
            let scope = opt_str(params, "scope").unwrap_or("sequence").to_owned();
            let target_id = opt_str(params, "target_id").unwrap_or("seq-1").to_owned();
            let rec = MarkerRecord {
                id: mid.clone(),
                scope,
                target_id,
                time: opt_f64(params, "time", 0.0).max(0.0),
                duration: opt_f64(params, "duration", 0.0).max(0.0),
                name: opt_str(params, "name").unwrap_or("Marker").to_owned(),
                comment: opt_str(params, "comment").unwrap_or("").to_owned(),
                color: opt_str(params, "color").unwrap_or("#3B82F6").to_owned(),
                kind: opt_str(params, "kind").unwrap_or("comment").to_owned(),
            };
            state.markers.insert(mid, rec.clone());
            bump_revision(state);
            Ok(ok_revision(state, json!({"marker": rec})))
        }
        "markers.export" => {
            let scope = opt_str(params, "scope");
            let ids = str_list(params, "marker_ids");
            let mut csv =
                String::from("id,scope,target_id,time,duration,name,comment,color,kind\n");
            let mut count = 0usize;
            for m in state.markers.values() {
                if scope.is_some_and(|s| m.scope != s) {
                    continue;
                }
                if !ids.is_empty() && !ids.contains(&m.id) {
                    continue;
                }
                csv.push_str(&format!(
                    "{},{},{},{:.4},{:.4},{},{},{},{}\n",
                    csv_escape(&m.id),
                    csv_escape(&m.scope),
                    csv_escape(&m.target_id),
                    m.time,
                    m.duration,
                    csv_escape(&m.name),
                    csv_escape(&m.comment),
                    csv_escape(&m.color),
                    csv_escape(&m.kind),
                ));
                count += 1;
            }
            Ok(json!({"format": "csv", "count": count, "csv": csv}))
        }
        "source_marks.update" => {
            check_revision(state, params)?;
            let scope = opt_str(params, "scope").unwrap_or("source").to_owned();
            let action = opt_str(params, "action").unwrap_or("in");
            let time = params.get("time").and_then(Value::as_f64);
            let marks = state.source_marks.entry(scope.clone()).or_default();
            match action {
                "out" => marks.out_time = time.map(|t| t.max(0.0)),
                "clear" => {
                    marks.in_time = None;
                    marks.out_time = None;
                }
                _ => marks.in_time = time.map(|t| t.max(0.0)),
            }
            let snapshot = marks.clone();
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"scope": scope, "marks": snapshot}),
            ))
        }
        _ => Err(DomainError::new(
            "UNKNOWN_COMMAND",
            format!("Unhandled op: {id}"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_channel_overflow_leaves_settings_and_revision_unchanged() {
        let mut state = EditorialVisualState::default();
        let before = state.clone();
        for channel in [u64::from(u32::MAX) + 1, u64::from(u32::MAX) + 2, u64::MAX] {
            let error = dispatch(
                &mut state,
                "capture.settings",
                &json!({"channel": channel, "device_id": "changed"}),
            )
            .unwrap_err();
            assert_eq!(error.code, "VALIDATION_ERROR");
            assert_eq!(state, before);
        }
        dispatch(&mut state, "capture.settings", &json!({"channel": 2})).unwrap();
        assert_eq!(state.capture_settings.channel, 2);
        dispatch(&mut state, "capture.settings", &json!({"channel": 0})).unwrap();
        assert_eq!(state.capture_settings.channel, 1);
    }
}
