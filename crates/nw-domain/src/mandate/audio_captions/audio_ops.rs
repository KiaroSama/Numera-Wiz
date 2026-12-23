//! Handlers for the 16 `audio.*` commands (gain, volume, loudness match,
//! mix peak normalize, ducking plan, extract plan, sound profiles, music remix).
use super::{
    AudioCaptionsState, AudioProfile, AutomationPoint, ClipAudioState, MAX_DBFS, MAX_GAIN_DB,
    MAX_LUFS, MIN_DBFS, MIN_GAIN_DB, MIN_LUFS, RemixPlan, RemixSegment, RemixSnapshot,
    clamp_finite, not_found, opt_bool, opt_f64, opt_str, opt_str_list, opt_u64, req_f64, req_str,
    validation_err,
};
use crate::{DomainError, Result};
use serde_json::{Value, json};

pub(super) fn handle(state: &mut AudioCaptionsState, id: &str, p: &Value) -> Option<Result<Value>> {
    match id {
        "audio.ducking.plan" => Some(ducking_plan(state, p)),
        "audio.extract" => Some(extract_plan(p)),
        "audio.gain.update" => Some(gain_update(state, p)),
        "audio.loudness.match" => Some(loudness_match(state, p)),
        "audio.mix_peak_normalize.plan" => Some(mix_peak_normalize_plan(state, p)),
        "audio.profiles.apply" => Some(profile_apply(state, p)),
        "audio.profiles.assign" => Some(profile_assign(state, p)),
        "audio.profiles.clear" => Some(profile_clear(state, p)),
        "audio.profiles.inspect" => Some(profile_inspect(state, p)),
        "audio.profiles.remove" => Some(profile_remove(state, p)),
        "audio.profiles.save" => Some(profile_save(state, p)),
        "audio.profiles.update" => Some(profile_update(state, p)),
        "audio.remix.inspect" => Some(remix_inspect(state, p)),
        "audio.remix.plan" => Some(remix_plan(state, p)),
        "audio.remix.revert" => Some(remix_revert(state, p)),
        "audio.volume.adjust" => Some(volume_adjust(state, p)),
        _ => None,
    }
}

fn ensure_clip<'a>(state: &'a mut AudioCaptionsState, clip_id: &str) -> &'a mut ClipAudioState {
    state
        .clip_audio
        .entry(clip_id.to_owned())
        .or_insert_with(|| ClipAudioState::ensure(clip_id))
}

fn ducking_plan(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let music_clips = opt_str_list(p, &["music_clip_ids"]);
    let trigger_clips = opt_str_list(p, &["trigger_clip_ids"]);
    if music_clips.is_empty() || trigger_clips.is_empty() {
        return Err(validation_err(
            "music_clip_ids",
            "music_clip_ids and trigger_clip_ids must be non-empty",
        ));
    }
    let target_gain = clamp_finite(
        opt_f64(p, &["target_gain", "target_gain_db"]).unwrap_or(-12.0),
        MIN_GAIN_DB,
        0.0,
        "target_gain",
    )?;
    let attack_ms = opt_u64(p, &["attack", "attack_ms"])
        .unwrap_or(150)
        .clamp(1, 5_000);
    let release_ms = opt_u64(p, &["release", "release_ms"])
        .unwrap_or(400)
        .clamp(10, 10_000);
    let sensitivity = clamp_finite(
        opt_f64(p, &["sensitivity"]).unwrap_or(0.6),
        0.0,
        1.0,
        "sensitivity",
    )?;

    let mut keyframes = Vec::new();
    let trigger_start = opt_u64(p, &["trigger_start_ms"]).unwrap_or(1_000);
    let trigger_end = opt_u64(p, &["trigger_end_ms"])
        .unwrap_or(trigger_start.saturating_add(3_000))
        .max(trigger_start.saturating_add(attack_ms + 1));

    for clip_id in &music_clips {
        let ramp_down_start = trigger_start.saturating_sub(attack_ms);
        keyframes.push(json!({"clip_id": clip_id, "time_ms": ramp_down_start, "gain_db": 0.0}));
        keyframes
            .push(json!({"clip_id": clip_id, "time_ms": trigger_start, "gain_db": target_gain}));
        keyframes.push(json!({"clip_id": clip_id, "time_ms": trigger_end, "gain_db": target_gain}));
        keyframes.push(json!({"clip_id": clip_id, "time_ms": trigger_end.saturating_add(release_ms), "gain_db": 0.0}));
    }

    Ok(json!({
        "status": "planned",
        "project_id": opt_str(p, &["project_id"]).unwrap_or("default"),
        "sequence_id": opt_str(p, &["sequence_id"]).unwrap_or("default"),
        "music_clip_ids": music_clips,
        "trigger_clip_ids": trigger_clips,
        "target_gain_db": target_gain,
        "attack_ms": attack_ms,
        "release_ms": release_ms,
        "sensitivity": sensitivity,
        "planned_keyframes": keyframes,
        "route": "ffmpeg_analysis_and_explicit_volume_automation",
        "revision": state.revision,
    }))
}

fn extract_plan(p: &Value) -> Result<Value> {
    let assets = opt_str_list(p, &["authorized_asset_ids", "asset_ids"]);
    if assets.is_empty() {
        return Err(validation_err(
            "authorized_asset_ids",
            "at least one asset id is required",
        ));
    }
    let output_format = opt_str(p, &["output_format"]).unwrap_or("flac");
    if !matches!(
        output_format,
        "flac" | "wav" | "aac" | "opus" | "mka" | "mp3"
    ) {
        return Err(validation_err(
            "output_format",
            format!("unsupported audio extract format '{output_format}'"),
        ));
    }
    let streams = opt_str_list(p, &["selected_streams"]);
    let stream_copy =
        matches!(output_format, "mka") && opt_bool(p, &["stream_copy"]).unwrap_or(true);
    Ok(json!({
        "status": "planned",
        "authorized_asset_ids": assets,
        "selected_streams": streams,
        "output_format": output_format,
        "destination_grant": opt_str(p, &["destination_grant"]),
        "import_result": opt_bool(p, &["import_result"]).unwrap_or(false),
        "strategy": if stream_copy { "stream_copy" } else { "transcode_explicit_encoder" },
    }))
}

fn gain_update(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let clip_ids = opt_str_list(p, &["clip_ids", "clip_id"]);
    if clip_ids.is_empty() {
        return Err(validation_err("clip_ids", "clip_ids must be non-empty"));
    }
    let mode = opt_str(p, &["mode"]).unwrap_or("set");
    let value = req_f64(p, &["value", "gain_db"])?;
    let mut updated = Vec::new();
    for clip_id in &clip_ids {
        let clip = ensure_clip(state, clip_id);
        let new_gain = match mode {
            "set" => clamp_finite(value, MIN_GAIN_DB, MAX_GAIN_DB, "value")?,
            "adjust" => clamp_finite(clip.gain_db + value, MIN_GAIN_DB, MAX_GAIN_DB, "value")?,
            "normalize" => {
                let target_peak = clamp_finite(value, MIN_DBFS, MAX_DBFS, "value")?;
                let measured = clip.measured_peak_dbfs.unwrap_or(-6.0);
                clamp_finite(
                    clip.gain_db + (target_peak - measured),
                    MIN_GAIN_DB,
                    MAX_GAIN_DB,
                    "value",
                )?
            }
            other => {
                return Err(validation_err(
                    "mode",
                    format!("unsupported gain mode '{other}'"),
                ));
            }
        };
        clip.gain_db = new_gain;
        updated.push(json!({
            "clip_id": clip.clip_id,
            "gain_db": clip.gain_db,
            "channel_layout": clip.channel_layout,
        }));
    }
    let rev = state.bump_revision();
    Ok(json!({
        "revision": rev,
        "mode": mode,
        "updated": updated,
        "measurement_scope": opt_str(p, &["measurement_scope"]).unwrap_or("clip"),
    }))
}

fn loudness_match(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let clip_ids = opt_str_list(p, &["clip_ids", "clip_id"]);
    if clip_ids.is_empty() {
        return Err(validation_err("clip_ids", "clip_ids must be non-empty"));
    }
    let target_lufs = clamp_finite(
        opt_f64(p, &["target_lufs"]).unwrap_or(-16.0),
        MIN_LUFS,
        MAX_LUFS,
        "target_lufs",
    )?;
    let scope = opt_str(p, &["measurement_scope"]).unwrap_or("final_signal");
    let mut results = Vec::new();
    for clip_id in &clip_ids {
        let clip = ensure_clip(state, clip_id);
        let measured = clip.measured_lufs.unwrap_or(-23.0);
        let delta = target_lufs - measured;
        clip.gain_db = clamp_finite(clip.gain_db + delta, MIN_GAIN_DB, MAX_GAIN_DB, "gain_db")?;
        clip.measured_lufs = Some(target_lufs);
        results.push(json!({
            "clip_id": clip.clip_id,
            "previous_lufs": measured,
            "target_lufs": target_lufs,
            "applied_delta_db": delta,
            "new_gain_db": clip.gain_db,
        }));
    }
    let rev = state.bump_revision();
    Ok(json!({
        "revision": rev,
        "measurement_scope": scope,
        "target_lufs": target_lufs,
        "clips": results,
    }))
}

fn mix_peak_normalize_plan(state: &AudioCaptionsState, p: &Value) -> Result<Value> {
    let target_dbfs = clamp_finite(
        opt_f64(p, &["target_dbfs"]).unwrap_or(-1.0),
        MIN_DBFS,
        MAX_DBFS,
        "target_dbfs",
    )?;
    let max_iterations = opt_u64(p, &["max_iterations"]).unwrap_or(3).clamp(1, 5);
    let measured_peak = opt_f64(p, &["measured_peak_dbfs"]).unwrap_or(-4.5);
    let proposed_gain = clamp_finite(
        target_dbfs - measured_peak,
        MIN_GAIN_DB,
        MAX_GAIN_DB,
        "proposed_gain_db",
    )?;
    Ok(json!({
        "status": "planned",
        "project_id": opt_str(p, &["project_id"]).unwrap_or("default"),
        "sequence_id": opt_str(p, &["sequence_id"]).unwrap_or("default"),
        "target_metric": "sample_peak_dbfs",
        "target_dbfs": target_dbfs,
        "measured_peak_dbfs": measured_peak,
        "proposed_gain_db": proposed_gain,
        "max_iterations": max_iterations,
        "output_layout": opt_str(p, &["output_layout"]).unwrap_or("stereo"),
        "limitation": "Targets sample peak dBFS, not LUFS or true peak.",
        "revision": state.revision,
    }))
}

fn profile_apply(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let preset_id = req_str(p, &["preset_id", "profile_id"])?;
    let clip_ids = opt_str_list(p, &["clip_ids", "clip_id"]);
    if clip_ids.is_empty() {
        return Err(validation_err("clip_ids", "clip_ids must be non-empty"));
    }
    let profile = state
        .audio_profiles
        .get(preset_id)
        .cloned()
        .ok_or_else(|| not_found("audio profile", preset_id))?;
    for clip_id in &clip_ids {
        let clip = ensure_clip(state, clip_id);
        clip.profile_id = Some(profile.id.clone());
        clip.role = Some(profile.role.clone());
        clip.profile_settings = profile.settings.clone();
        clip.profile_owned_effects = vec![format!("profile_eq:{}", profile.role)];
    }
    let rev = state.bump_revision();
    Ok(
        json!({"revision": rev, "preset_id": profile.id, "role": profile.role, "clip_ids": clip_ids}),
    )
}

fn profile_assign(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let role = req_str(p, &["role"])?.to_ascii_lowercase();
    if !matches!(role.as_str(), "dialogue" | "music" | "sfx" | "ambience") {
        return Err(validation_err(
            "role",
            "role must be one of dialogue, music, sfx, ambience",
        ));
    }
    let clip_ids = opt_str_list(p, &["clip_ids", "clip_id"]);
    if clip_ids.is_empty() {
        return Err(validation_err("clip_ids", "clip_ids must be non-empty"));
    }
    for clip_id in &clip_ids {
        let clip = ensure_clip(state, clip_id);
        clip.role = Some(role.clone());
    }
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "role": role, "clip_ids": clip_ids}))
}

fn profile_clear(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let clip_ids = opt_str_list(p, &["clip_ids", "clip_id"]);
    if clip_ids.is_empty() {
        return Err(validation_err("clip_ids", "clip_ids must be non-empty"));
    }
    for clip_id in &clip_ids {
        let clip = ensure_clip(state, clip_id);
        clip.role = None;
        clip.profile_id = None;
        clip.profile_settings = json!({});
        clip.profile_owned_effects.clear();
        // Deliberately preserve `user_effects` per contract.
    }
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "cleared_clip_ids": clip_ids}))
}

fn profile_inspect(state: &AudioCaptionsState, p: &Value) -> Result<Value> {
    let clip_ids = opt_str_list(p, &["clip_ids", "clip_id"]);
    let clips: Vec<Value> = if clip_ids.is_empty() {
        state
            .clip_audio
            .values()
            .map(|c| serde_json::to_value(c).unwrap_or(json!({})))
            .collect()
    } else {
        clip_ids
            .iter()
            .map(|id| {
                state
                    .clip_audio
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| ClipAudioState::ensure(id))
            })
            .map(|c| serde_json::to_value(c).unwrap_or(json!({})))
            .collect()
    };
    let profiles: Vec<&AudioProfile> = state.audio_profiles.values().collect();
    Ok(json!({"clips": clips, "profiles": profiles, "revision": state.revision}))
}

fn profile_remove(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let preset_id = req_str(p, &["preset_id", "profile_id"])?;
    let profile = state
        .audio_profiles
        .get(preset_id)
        .ok_or_else(|| not_found("audio profile", preset_id))?;
    if profile.builtin {
        return Err(DomainError::new(
            "VALIDATION_ERROR",
            "cannot remove built-in sound profile",
        ));
    }
    state.audio_profiles.remove(preset_id);
    // Applied effects on clips remain untouched per contract.
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "removed_preset_id": preset_id}))
}

fn profile_save(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let name = req_str(p, &["name"])?;
    let role = opt_str(p, &["role"])
        .unwrap_or("dialogue")
        .to_ascii_lowercase();
    let id = opt_str(p, &["profile_id", "preset_id"])
        .map(str::to_owned)
        .unwrap_or_else(|| state.alloc_id("profile"));
    let settings = p
        .get("typed_settings")
        .or_else(|| p.get("settings"))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let next_ver = state
        .audio_profiles
        .get(&id)
        .map(|existing| existing.version + 1)
        .unwrap_or(1);
    let profile = AudioProfile {
        id: id.clone(),
        name: name.to_owned(),
        role,
        version: next_ver,
        builtin: false,
        settings,
    };
    state.audio_profiles.insert(id.clone(), profile.clone());
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "profile": profile}))
}

fn profile_update(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let clip_ids = opt_str_list(p, &["clip_ids", "clip_id"]);
    if clip_ids.is_empty() {
        return Err(validation_err("clip_ids", "clip_ids must be non-empty"));
    }
    let patch = p
        .get("typed_setting_patch")
        .or_else(|| p.get("patch"))
        .and_then(Value::as_object)
        .ok_or_else(|| validation_err("typed_setting_patch", "patch must be a JSON object"))?;
    for clip_id in &clip_ids {
        let clip = ensure_clip(state, clip_id);
        if !clip.profile_settings.is_object() {
            clip.profile_settings = json!({});
        }
        if let Some(obj) = clip.profile_settings.as_object_mut() {
            for (k, v) in patch {
                obj.insert(k.clone(), v.clone());
            }
        }
    }
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "updated_clip_ids": clip_ids}))
}

fn remix_plan(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let clip_id = req_str(p, &["clip_id"])?;
    let clip_duration = opt_u64(p, &["current_duration_ms", "original_duration_ms"])
        .unwrap_or_else(|| {
            state
                .clip_audio
                .get(clip_id)
                .map(|c| c.duration_ms)
                .unwrap_or(10_000)
        });
    let target_duration_ms = opt_u64(p, &["target_duration_ms", "target_duration"])
        .unwrap_or(clip_duration)
        .max(500);
    let crossfade_ms = opt_u64(p, &["crossfade_ms"]).unwrap_or(250).min(2_000);
    let beat_grid_source = opt_str(p, &["beat_grid_asset_or_provider"]).unwrap_or("uniform_grid");
    let segment_count = ((target_duration_ms as f64) / 4_000.0)
        .ceil()
        .clamp(1.0, 32.0) as usize;

    let original_state_id = state.alloc_id("remix_orig");
    let original_segments = vec![RemixSegment {
        index: 0,
        start_ms: 0,
        end_ms: clip_duration,
        variation: "original".to_owned(),
        crossfade_ms: 0,
    }];
    state.remix_snapshots.insert(
        original_state_id.clone(),
        RemixSnapshot {
            original_state_id: original_state_id.clone(),
            clip_id: clip_id.to_owned(),
            original_duration_ms: clip_duration,
            original_segments,
        },
    );

    let seg_len = target_duration_ms / (segment_count as u64);
    let mut segments = Vec::with_capacity(segment_count);
    let mut cursor = 0u64;
    for i in 0..segment_count {
        let end = if i + 1 == segment_count {
            target_duration_ms
        } else {
            cursor.saturating_add(seg_len)
        };
        let variation = if i == 0 {
            "intro"
        } else if i + 1 == segment_count {
            "outro"
        } else {
            "body"
        };
        segments.push(RemixSegment {
            index: i,
            start_ms: cursor,
            end_ms: end,
            variation: variation.to_owned(),
            crossfade_ms: if i == 0 { 0 } else { crossfade_ms },
        });
        cursor = end;
    }

    let plan = RemixPlan {
        clip_id: clip_id.to_owned(),
        target_duration_ms,
        original_duration_ms: clip_duration,
        original_state_id: original_state_id.clone(),
        beat_grid_source: beat_grid_source.to_owned(),
        segments,
        constraints: p.get("constraints").cloned().unwrap_or_else(|| json!({})),
        status: "planned".to_owned(),
    };
    let clip = ensure_clip(state, clip_id);
    clip.duration_ms = target_duration_ms;
    state.remix_plans.insert(clip_id.to_owned(), plan.clone());
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "plan": plan}))
}

fn remix_inspect(state: &AudioCaptionsState, p: &Value) -> Result<Value> {
    let clip_id = req_str(p, &["clip_id"])?;
    let plan = state
        .remix_plans
        .get(clip_id)
        .ok_or_else(|| not_found("remix plan", clip_id))?;
    Ok(json!({"plan": plan, "revision": state.revision}))
}

fn remix_revert(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let clip_id = req_str(p, &["clip_id"])?;
    let original_state_id = req_str(p, &["original_state_id"])?;
    let snapshot = state
        .remix_snapshots
        .get(original_state_id)
        .cloned()
        .ok_or_else(|| not_found("remix snapshot", original_state_id))?;
    if snapshot.clip_id != clip_id {
        return Err(validation_err(
            "original_state_id",
            "snapshot does not belong to requested clip_id",
        ));
    }
    let clip = ensure_clip(state, clip_id);
    clip.duration_ms = snapshot.original_duration_ms;
    state.remix_plans.remove(clip_id);
    let rev = state.bump_revision();
    Ok(json!({
        "revision": rev,
        "clip_id": clip_id,
        "restored_duration_ms": snapshot.original_duration_ms,
        "restored_state_id": original_state_id,
    }))
}

fn volume_adjust(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let clip_ids = opt_str_list(p, &["clip_ids", "clip_id"]);
    if clip_ids.is_empty() {
        return Err(validation_err("clip_ids", "clip_ids must be non-empty"));
    }
    let delta_db = opt_f64(p, &["delta_db"]).unwrap_or(1.0);
    let policy = opt_str(p, &["automation_policy"]).unwrap_or("offset_entire_curve");
    let min_db = p
        .get("native_db_bounds")
        .and_then(|b| b.get("min"))
        .and_then(Value::as_f64)
        .unwrap_or(MIN_GAIN_DB);
    let max_db = p
        .get("native_db_bounds")
        .and_then(|b| b.get("max"))
        .and_then(Value::as_f64)
        .unwrap_or(MAX_GAIN_DB);

    let mut adjusted = Vec::new();
    for clip_id in &clip_ids {
        let (cid, gain) = {
            let clip = ensure_clip(state, clip_id);
            clip.gain_db = clamp_finite(clip.gain_db + delta_db, min_db, max_db, "delta_db")?;
            (clip.clip_id.clone(), clip.gain_db)
        };
        if policy == "offset_entire_curve" {
            for pt in &mut state.automation_points {
                if pt.target_id == *clip_id && pt.parameter == "volume" {
                    pt.value = (pt.value + delta_db).clamp(min_db, max_db);
                }
            }
            // Touch helper type so compiler knows AutomationPoint is used consistently.
            let _: Option<&AutomationPoint> = state.automation_points.first();
        }
        adjusted.push(json!({"clip_id": cid, "gain_db": gain}));
    }
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "automation_policy": policy, "adjusted": adjusted}))
}
