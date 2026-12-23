//! Handlers for `mixer.*` (8), `automation.*` (6), and `keyframes.*` (5).
use super::{
    ActiveGesture, AudioCaptionsState, AutomationMode, AutomationPass, AutomationPoint, Bus,
    Keyframe, MAX_GAIN_DB, MAX_PAN, MIN_GAIN_DB, MIN_PAN, SendRoute, Strip, clamp_finite,
    not_found, opt_bool, opt_f64, opt_i64, opt_str, opt_str_list, opt_u64, req_f64, req_str,
    validation_err,
};
use crate::{DomainError, Result};
use serde_json::{Value, json};

pub(super) fn handle(state: &mut AudioCaptionsState, id: &str, p: &Value) -> Option<Result<Value>> {
    match id {
        "mixer.buses.add" => Some(buses_add(state, p)),
        "mixer.buses.remove" => Some(buses_remove(state, p)),
        "mixer.controls.update" => Some(controls_update(state, p)),
        "mixer.inspect" => Some(mixer_inspect(state, p)),
        "mixer.sends.add" => Some(sends_add(state, p)),
        "mixer.sends.remove" => Some(sends_remove(state, p)),
        "mixer.sends.update" => Some(sends_update(state, p)),
        "mixer.strips.update" => Some(strips_update(state, p)),
        "automation.gestures.begin" => Some(gestures_begin(state, p)),
        "automation.gestures.end" => Some(gestures_end(state, p)),
        "automation.mode.set" => Some(mode_set(state, p)),
        "automation.points.write" => Some(points_write(state, p)),
        "automation.record.start" => Some(record_start(state, p)),
        "automation.record.stop" => Some(record_stop(state, p)),
        "keyframes.clear" => Some(kf_clear(state, p)),
        "keyframes.move" => Some(kf_move(state, p)),
        "keyframes.remove" => Some(kf_remove(state, p)),
        "keyframes.set" => Some(kf_set(state, p)),
        "keyframes.update" => Some(kf_update(state, p)),
        _ => None,
    }
}

fn buses_add(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let name = req_str(p, &["name"])?;
    let output_id = opt_str(p, &["output_id"]).unwrap_or("master");
    if output_id != "output" && !state.buses.contains_key(output_id) {
        return Err(not_found("output bus", output_id));
    }
    let id = opt_str(p, &["bus_id"])
        .map(str::to_owned)
        .unwrap_or_else(|| state.alloc_id("bus"));
    let bus = Bus {
        id: id.clone(),
        sequence_id: opt_str(p, &["sequence_id"]).unwrap_or("default").to_owned(),
        name: name.to_owned(),
        channel_layout: opt_str(p, &["channel_layout"])
            .unwrap_or("stereo")
            .to_owned(),
        output_id: output_id.to_owned(),
        gain_db: 0.0,
        pan: 0.0,
        mute: false,
        solo: false,
    };
    state.buses.insert(id.clone(), bus.clone());
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "bus": bus}))
}

fn buses_remove(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let bus_id = req_str(p, &["bus_id"])?;
    if bus_id == "master" {
        return Err(DomainError::new(
            "VALIDATION_ERROR",
            "cannot remove the master bus",
        ));
    }
    if !state.buses.contains_key(bus_id) {
        return Err(not_found("bus", bus_id));
    }
    let replacement = opt_str(p, &["replacement_output_id"]).unwrap_or("master");
    if replacement == bus_id || (replacement != "output" && !state.buses.contains_key(replacement))
    {
        return Err(validation_err(
            "replacement_output_id",
            "replacement output must be an existing other bus or 'output'",
        ));
    }
    for strip in state.strips.values_mut() {
        if strip.routing_output_id == bus_id {
            strip.routing_output_id = replacement.to_owned();
        }
    }
    for bus in state.buses.values_mut() {
        if bus.output_id == bus_id {
            bus.output_id = replacement.to_owned();
        }
    }
    state.sends.retain(|_, s| s.target_bus_id != bus_id);
    state.buses.remove(bus_id);
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "removed_bus_id": bus_id, "replacement_output_id": replacement}))
}

fn controls_update(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let targets = opt_str_list(p, &["strip_ids", "explicit strip_or_clip_ids", "strip_id"]);
    if targets.is_empty() {
        return Err(validation_err(
            "strip_ids",
            "at least one target id is required",
        ));
    }
    let control = req_str(p, &["control"])?.to_ascii_lowercase();
    let value = p
        .get("value")
        .ok_or_else(|| validation_err("value", "missing control value"))?;
    for target in &targets {
        let mut applied = false;
        if let Some(strip) = state.strips.get_mut(target) {
            apply_control_to_strip(strip, &control, value)?;
            applied = true;
        }
        if let Some(bus) = state.buses.get_mut(target) {
            apply_control_to_bus(bus, &control, value)?;
            applied = true;
        }
        if !applied {
            state
                .mixer_controls
                .insert(format!("{target}.{control}"), value.clone());
        }
    }
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "targets": targets, "control": control, "value": value}))
}

fn apply_control_to_strip(strip: &mut Strip, control: &str, value: &Value) -> Result<()> {
    match control {
        "gain" | "gain_db" | "volume" => {
            let v = value
                .as_f64()
                .ok_or_else(|| validation_err("value", "gain must be numeric"))?;
            strip.gain_db = clamp_finite(v, MIN_GAIN_DB, MAX_GAIN_DB, "value")?;
        }
        "pan" => {
            let v = value
                .as_f64()
                .ok_or_else(|| validation_err("value", "pan must be numeric"))?;
            strip.pan = clamp_finite(v, MIN_PAN, MAX_PAN, "value")?;
        }
        "mute" => strip.mute = value.as_bool().unwrap_or(false),
        "solo" => strip.solo = value.as_bool().unwrap_or(false),
        "record_arm" => strip.record_arm = value.as_bool().unwrap_or(false),
        _ => {}
    }
    Ok(())
}

fn apply_control_to_bus(bus: &mut Bus, control: &str, value: &Value) -> Result<()> {
    match control {
        "gain" | "gain_db" | "volume" => {
            let v = value
                .as_f64()
                .ok_or_else(|| validation_err("value", "gain must be numeric"))?;
            bus.gain_db = clamp_finite(v, MIN_GAIN_DB, MAX_GAIN_DB, "value")?;
        }
        "pan" => {
            let v = value
                .as_f64()
                .ok_or_else(|| validation_err("value", "pan must be numeric"))?;
            bus.pan = clamp_finite(v, MIN_PAN, MAX_PAN, "value")?;
        }
        "mute" => bus.mute = value.as_bool().unwrap_or(false),
        "solo" => bus.solo = value.as_bool().unwrap_or(false),
        _ => {}
    }
    Ok(())
}

fn mixer_inspect(state: &AudioCaptionsState, p: &Value) -> Result<Value> {
    let filter_ids = opt_str_list(p, &["strip_ids"]);
    let strips: Vec<&Strip> = state
        .strips
        .values()
        .filter(|s| filter_ids.is_empty() || filter_ids.contains(&s.id))
        .collect();
    Ok(json!({
        "revision": state.revision,
        "automation_mode": state.automation_mode,
        "recording_active": state.recording_active,
        "buses": state.buses.values().collect::<Vec<_>>(),
        "strips": strips,
        "sends": state.sends.values().collect::<Vec<_>>(),
        "controls": state.mixer_controls,
    }))
}

fn sends_add(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let source = req_str(p, &["source_strip_id"])?;
    let target = req_str(p, &["target_bus_id"])?;
    if !state.buses.contains_key(target) {
        return Err(not_found("target bus", target));
    }
    let pre_fader = matches!(
        opt_str(p, &["pre_or_post"]).unwrap_or("post"),
        "pre" | "pre_fader"
    );
    let gain_db = clamp_finite(
        opt_f64(p, &["gain", "gain_db"]).unwrap_or(0.0),
        MIN_GAIN_DB,
        MAX_GAIN_DB,
        "gain",
    )?;
    let id = opt_str(p, &["send_id"])
        .map(str::to_owned)
        .unwrap_or_else(|| state.alloc_id("send"));
    let send = SendRoute {
        id: id.clone(),
        source_strip_id: source.to_owned(),
        target_bus_id: target.to_owned(),
        pre_fader,
        gain_db,
        enabled: true,
    };
    state.sends.insert(id, send.clone());
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "send": send}))
}

fn sends_remove(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let send_id = req_str(p, &["send_id"])?;
    if state.sends.remove(send_id).is_none() {
        return Err(not_found("send", send_id));
    }
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "removed_send_id": send_id}))
}

fn sends_update(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let send_id = req_str(p, &["send_id"])?;
    let patch = p.get("patch").unwrap_or(p);
    if let Some(target) = opt_str(patch, &["target_bus_id"])
        && !state.buses.contains_key(target)
    {
        return Err(not_found("target bus", target));
    }
    let send = state
        .sends
        .get_mut(send_id)
        .ok_or_else(|| not_found("send", send_id))?;
    if let Some(gain) = opt_f64(patch, &["gain", "gain_db"]) {
        send.gain_db = clamp_finite(gain, MIN_GAIN_DB, MAX_GAIN_DB, "gain_db")?;
    }
    if let Some(pre_post) = opt_str(patch, &["pre_or_post"]) {
        send.pre_fader = matches!(pre_post, "pre" | "pre_fader");
    }
    if let Some(pre) = opt_bool(patch, &["pre_fader"]) {
        send.pre_fader = pre;
    }
    if let Some(enabled) = opt_bool(patch, &["enabled"]) {
        send.enabled = enabled;
    }
    if let Some(target) = opt_str(patch, &["target_bus_id"]) {
        send.target_bus_id = target.to_owned();
    }
    let out = send.clone();
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "send": out}))
}

fn strips_update(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let strip_id = req_str(p, &["strip_id"])?;
    let routing_candidate = opt_str(p, &["routing_output_id", "output_id"]);
    if let Some(target) = routing_candidate
        && target != "output"
        && !state.buses.contains_key(target)
    {
        return Err(not_found("output bus", target));
    }
    let strip = state
        .strips
        .entry(strip_id.to_owned())
        .or_insert_with(|| Strip {
            id: strip_id.to_owned(),
            sequence_id: opt_str(p, &["sequence_id"]).unwrap_or("default").to_owned(),
            name: strip_id.to_owned(),
            routing_output_id: "master".to_owned(),
            automation_mode: AutomationMode::Read,
            gain_db: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
            record_arm: false,
            channel_layout: "stereo".to_owned(),
        });
    if let Some(name) = opt_str(p, &["name"]) {
        strip.name = name.to_owned();
    }
    if let Some(routing) = routing_candidate {
        strip.routing_output_id = routing.to_owned();
    }
    if let Some(mode_raw) = opt_str(p, &["mode", "automation_mode"]) {
        strip.automation_mode = AutomationMode::parse(mode_raw).ok_or_else(|| {
            validation_err("mode", format!("unknown automation mode '{mode_raw}'"))
        })?;
    }
    if let Some(layout) = opt_str(p, &["channel_layout"]) {
        strip.channel_layout = layout.to_owned();
    }
    let out = strip.clone();
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "strip": out}))
}

fn gestures_begin(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let gesture_id = req_str(p, &["gesture_id"])?;
    let target_id = req_str(p, &["target", "target_id"])?;
    let parameter = req_str(p, &["parameter"])?;
    let start_time_ms = opt_u64(p, &["time_ms", "time"]).unwrap_or(0);
    let previous_points = state
        .automation_points
        .iter()
        .filter(|pt| pt.target_id == target_id && pt.parameter == parameter)
        .cloned()
        .collect();
    state.active_gestures.insert(
        gesture_id.to_owned(),
        ActiveGesture {
            gesture_id: gesture_id.to_owned(),
            target_id: target_id.to_owned(),
            parameter: parameter.to_owned(),
            start_time_ms,
            previous_points,
            staged_points: Vec::new(),
        },
    );
    Ok(json!({"gesture_id": gesture_id, "status": "active", "revision": state.revision}))
}

fn gestures_end(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let gesture_id = req_str(p, &["gesture_id"])?;
    let commit = opt_bool(p, &["commit"]).unwrap_or(false);
    let gesture = state
        .active_gestures
        .remove(gesture_id)
        .ok_or_else(|| not_found("automation gesture", gesture_id))?;
    if commit {
        for pt in gesture.staged_points {
            state.automation_points.push(pt);
        }
        sort_automation_points(&mut state.automation_points);
        let rev = state.bump_revision();
        return Ok(json!({"gesture_id": gesture_id, "committed": true, "revision": rev}));
    }
    Ok(json!({"gesture_id": gesture_id, "committed": false, "revision": state.revision}))
}

fn mode_set(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let raw = req_str(p, &["mode"])?;
    let mode = AutomationMode::parse(raw)
        .ok_or_else(|| validation_err("mode", format!("unknown automation mode '{raw}'")))?;
    let clip_ids = opt_str_list(p, &["clip_ids", "clip_id"]);
    if clip_ids.is_empty() {
        state.automation_mode = mode;
    } else {
        for cid in &clip_ids {
            let clip = state
                .clip_audio
                .entry(cid.clone())
                .or_insert_with(|| super::ClipAudioState::ensure(cid));
            clip.automation_mode = mode;
        }
    }
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "mode": mode, "clip_ids": clip_ids}))
}

fn points_write(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let target_id = req_str(p, &["target", "target_id"])?;
    let parameter = opt_str(p, &["parameter"]).unwrap_or("volume");
    let points = p
        .get("points")
        .and_then(Value::as_array)
        .ok_or_else(|| validation_err("points", "points must be an array"))?;
    if let Some(range) = p.get("replace_range") {
        let start = opt_u64(range, &["start_ms", "start"]).unwrap_or(0);
        let end = opt_u64(range, &["end_ms", "end"]).unwrap_or(u64::MAX);
        state.automation_points.retain(|pt| {
            !(pt.target_id == target_id
                && pt.parameter == parameter
                && pt.time_ms >= start
                && pt.time_ms <= end)
        });
    }
    let mut written = 0usize;
    for item in points {
        let time_ms = opt_u64(item, &["time_ms", "time"]).unwrap_or(0);
        let value = req_f64(item, &["value"])?;
        let interpolation = opt_str(item, &["interpolation"])
            .unwrap_or("linear")
            .to_owned();
        let pid = state.alloc_id("apt");
        state.automation_points.push(AutomationPoint {
            id: pid,
            target_id: target_id.to_owned(),
            parameter: parameter.to_owned(),
            time_ms,
            value,
            interpolation,
        });
        written += 1;
    }
    sort_automation_points(&mut state.automation_points);
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "target_id": target_id, "parameter": parameter, "written": written}))
}

fn record_start(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let pass_id = req_str(p, &["pass_id"])?;
    let target_ids = opt_str_list(p, &["target_ids"]);
    let start_time_ms = opt_u64(p, &["time_ms", "time"]).unwrap_or(0);
    state.recording_active = true;
    state.active_passes.insert(
        pass_id.to_owned(),
        AutomationPass {
            pass_id: pass_id.to_owned(),
            sequence_id: opt_str(p, &["sequence_id"]).unwrap_or("default").to_owned(),
            target_ids,
            start_time_ms,
            staged_points: Vec::new(),
        },
    );
    Ok(json!({"pass_id": pass_id, "recording_active": true, "revision": state.revision}))
}

fn record_stop(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let pass_id = req_str(p, &["pass_id"])?;
    let commit = opt_bool(p, &["commit"]).unwrap_or(false);
    let pass = state
        .active_passes
        .remove(pass_id)
        .ok_or_else(|| not_found("automation pass", pass_id))?;
    state.recording_active = !state.active_passes.is_empty();
    if commit {
        for pt in pass.staged_points {
            state.automation_points.push(pt);
        }
        sort_automation_points(&mut state.automation_points);
        let rev = state.bump_revision();
        return Ok(
            json!({"pass_id": pass_id, "committed": true, "recording_active": state.recording_active, "revision": rev}),
        );
    }
    Ok(
        json!({"pass_id": pass_id, "committed": false, "recording_active": state.recording_active, "revision": state.revision}),
    )
}

fn kf_clear(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let target_id = p
        .get("target")
        .and_then(|t| opt_str(t, &["strip_id", "target_id"]))
        .or_else(|| opt_str(p, &["target_id", "strip_id"]))
        .ok_or_else(|| validation_err("target", "target strip_id is required"))?;
    let parameter = p
        .get("target")
        .and_then(|t| opt_str(t, &["parameter"]))
        .or_else(|| opt_str(p, &["parameter"]));
    let range = p.get("range");
    let start = range.and_then(|r| opt_u64(r, &["start_ms", "start"]));
    let end = range.and_then(|r| opt_u64(r, &["end_ms", "end"]));
    let before = state.keyframes.len();
    state.keyframes.retain(|kf| {
        if kf.target_id != target_id {
            return true;
        }
        if let Some(param) = parameter
            && kf.parameter != param
        {
            return true;
        }
        match (start, end) {
            (Some(s), Some(e)) => kf.time_ms < s || kf.time_ms > e,
            _ => false,
        }
    });
    let removed = before - state.keyframes.len();
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "removed": removed}))
}

fn kf_set(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let target_id = req_str(p, &["effect_instance_id", "target_id", "strip_id"])?;
    let parameter = req_str(p, &["parameter"])?;
    let time_ms = opt_u64(p, &["time_ms", "time"]).unwrap_or(0);
    let value = req_f64(p, &["value"])?;
    let interpolation = opt_str(p, &["interpolation"])
        .unwrap_or("linear")
        .to_owned();
    let id =
        if let Some(existing) = state.keyframes.iter_mut().find(|kf| {
            kf.target_id == target_id && kf.parameter == parameter && kf.time_ms == time_ms
        }) {
            existing.value = value;
            existing.interpolation = interpolation;
            existing.id.clone()
        } else {
            let new_id = state.alloc_id("kf");
            state.keyframes.push(Keyframe {
                id: new_id.clone(),
                target_id: target_id.to_owned(),
                parameter: parameter.to_owned(),
                time_ms,
                value,
                interpolation,
                in_tangent: opt_f64(p, &["in_tangent"]),
                out_tangent: opt_f64(p, &["out_tangent"]),
            });
            new_id
        };
    sort_keyframes(&mut state.keyframes);
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "keyframe_id": id, "time_ms": time_ms, "value": value}))
}

fn kf_move(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let ids = opt_str_list(p, &["keyframe_ids", "keyframe_id"]);
    if ids.is_empty() {
        return Err(validation_err(
            "keyframe_ids",
            "keyframe_ids must be non-empty",
        ));
    }
    let delta = opt_i64(p, &["delta_ms", "delta", "delta_or_times"]).unwrap_or(0);
    let mut moved = 0usize;
    for kf in &mut state.keyframes {
        if ids.contains(&kf.id) {
            let next = (kf.time_ms as i128 + delta as i128).max(0) as u64;
            kf.time_ms = next;
            moved += 1;
        }
    }
    if moved == 0 {
        return Err(not_found("keyframe", &ids[0]));
    }
    sort_keyframes(&mut state.keyframes);
    let rev = state.bump_revision();
    Ok(
        json!({"revision": rev, "moved": moved, "collision_policy": opt_str(p, &["collision_policy"]).unwrap_or("keep_both")}),
    )
}

fn kf_remove(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let ids = opt_str_list(p, &["keyframe_ids", "keyframe_id"]);
    if ids.is_empty() {
        return Err(validation_err(
            "keyframe_ids",
            "keyframe_ids must be non-empty",
        ));
    }
    let before = state.keyframes.len();
    state.keyframes.retain(|kf| !ids.contains(&kf.id));
    let removed = before - state.keyframes.len();
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "removed": removed}))
}

fn kf_update(state: &mut AudioCaptionsState, p: &Value) -> Result<Value> {
    let ids = opt_str_list(p, &["keyframe_ids", "keyframe_id"]);
    if ids.is_empty() {
        return Err(validation_err(
            "keyframe_ids",
            "keyframe_ids must be non-empty",
        ));
    }
    let interp = opt_str(p, &["interpolation"]);
    let in_t = opt_f64(p, &["in_tangent"]);
    let out_t = opt_f64(p, &["out_tangent"]);
    let mut updated = 0usize;
    for kf in &mut state.keyframes {
        if ids.contains(&kf.id) {
            if let Some(mode) = interp {
                kf.interpolation = mode.to_owned();
            }
            if in_t.is_some() {
                kf.in_tangent = in_t;
            }
            if out_t.is_some() {
                kf.out_tangent = out_t;
            }
            updated += 1;
        }
    }
    if updated == 0 {
        return Err(not_found("keyframe", &ids[0]));
    }
    let rev = state.bump_revision();
    Ok(json!({"revision": rev, "updated": updated}))
}

fn sort_automation_points(points: &mut [AutomationPoint]) {
    points.sort_by(|a, b| {
        a.target_id
            .cmp(&b.target_id)
            .then_with(|| a.parameter.cmp(&b.parameter))
            .then_with(|| a.time_ms.cmp(&b.time_ms))
    });
}

fn sort_keyframes(keyframes: &mut [Keyframe]) {
    keyframes.sort_by(|a, b| {
        a.target_id
            .cmp(&b.target_id)
            .then_with(|| a.parameter.cmp(&b.parameter))
            .then_with(|| a.time_ms.cmp(&b.time_ms))
    });
}
