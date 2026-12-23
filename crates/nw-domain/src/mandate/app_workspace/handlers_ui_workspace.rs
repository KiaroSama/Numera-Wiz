//! Handlers for UI workspace, layout, panels, guides, monitors, appearance, locale, mode & session.

use serde_json::{Value, json};

use crate::{DomainError, Result};

use super::{
    AppWorkspaceState, bool_arg, ensure_session_obj, f64_arg, non_empty_string, opt_str,
    session_field_mut, slug_id, str_arg, u64_arg,
};

pub(crate) fn handle(
    state: &mut AppWorkspaceState,
    id: &str,
    params: &Value,
) -> Option<Result<Value>> {
    let res = match id {
        "ui.appearance.update" => Ok(handle_appearance(state, params)),
        "ui.locale.update" => Ok(handle_locale(state, params)),
        "ui.mode.update" => Ok(handle_mode(state, params)),
        "ui.window.update" => Ok(handle_window(state, params)),
        "ui.layout.update" => Ok(handle_layout(state, params)),
        "ui.workspaces.apply" => handle_workspace_apply(state, params),
        "ui.workspaces.save" => Ok(handle_workspace_save(state, params)),
        "ui.panels.show" => Ok(handle_panel_show(state, params)),
        "ui.panels.close" => Ok(handle_panel_close(state, params)),
        "ui.dialogs.open" => Ok(handle_dialog_open(state, params)),
        "ui.guides.add" => Ok(handle_guide_add(state, params)),
        "ui.guides.remove" => Ok(handle_guide_remove(state, params)),
        "ui.guide_presets.save" => Ok(handle_guide_preset_save(state, params)),
        "ui.guide_presets.apply" => handle_guide_preset_apply(state, params),
        "ui.guide_presets.remove" => Ok(handle_guide_preset_remove(state, params)),
        "ui.monitors.update" => Ok(handle_monitor_update(state, params)),
        "ui.monitor_overlays.update" => Ok(handle_monitor_overlay(state, params)),
        "ui.comparison.update" => Ok(handle_comparison(state, params)),
        "ui.host.open_asset" => Ok(handle_host_open_asset(state, params)),
        "ui.host.open_owned_location" => Ok(handle_host_open_owned_location(state, params)),
        "ui.tools.select" => Ok(handle_tool_select(state, params)),
        "ui.session.inspect" => Ok(handle_session_inspect(state, params)),
        "ui.session.close" => Ok(handle_session_close(state, params)),
        _ => return None,
    };
    Some(res)
}

fn handle_appearance(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let obj = ensure_session_obj(&mut state.ui_session);
    if let Some(theme) = opt_str(params, "theme") {
        obj.insert("theme".into(), json!(theme));
        state
            .settings
            .insert("appearance.theme".into(), json!(theme));
    }
    let zoom = f64_arg(params, &["interface_zoom", "zoom"], 1.0).clamp(0.5, 3.0);
    obj.insert("interface_zoom".into(), json!(zoom));
    state
        .settings
        .insert("appearance.interface_zoom".into(), json!(zoom));
    let rev = state.bump();
    json!({"revision": rev, "interface_zoom": zoom, "theme": state.ui_session.get("theme").cloned().unwrap_or(json!("dark"))})
}

fn handle_locale(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let locale = non_empty_string(params, "locale", "en");
    let fallback = non_empty_string(params, "fallback", "en");
    ensure_session_obj(&mut state.ui_session).insert("locale".into(), json!(locale));
    state
        .settings
        .insert("appearance.locale".into(), json!(locale));
    let rev = state.bump();
    json!({"revision": rev, "locale": locale, "fallback": fallback, "restart_required": true})
}

fn handle_mode(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let mode = non_empty_string(params, "mode", "edit");
    ensure_session_obj(&mut state.ui_session).insert("mode".into(), json!(mode));
    let rev = state.bump();
    state.record_event("ui.mode.update", json!({"mode": mode}));
    json!({"revision": rev, "mode": mode})
}

fn handle_window(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let fs = bool_arg(params, &["desired_fullscreen", "fullscreen"], false);
    ensure_session_obj(&mut state.ui_session).insert("fullscreen".into(), json!(fs));
    let rev = state.bump();
    json!({"revision": rev, "fullscreen": fs})
}

fn handle_layout(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let action = non_empty_string(params, "typed_dock_action", "noop");
    ensure_session_obj(&mut state.ui_session).insert("last_dock_action".into(), json!(action));
    let rev = state.bump();
    json!({"revision": rev, "action": action, "layout_revision": rev})
}

fn handle_workspace_apply(state: &mut AppWorkspaceState, params: &Value) -> Result<Value> {
    let wid = non_empty_string(params, "workspace_id", "editing");
    let ws = state
        .workspaces
        .get(&wid)
        .cloned()
        .ok_or_else(DomainError::object_not_found)?;
    if let Some(panels) = ws.get("panels").and_then(Value::as_object) {
        state.panels.clear();
        for (k, v) in panels {
            state.panels.insert(k.clone(), v.as_bool().unwrap_or(false));
        }
    }
    ensure_session_obj(&mut state.ui_session).insert("workspace_id".into(), json!(wid));
    let rev = state.bump();
    state.record_event("ui.workspaces.apply", json!({"workspace_id": wid}));
    Ok(json!({"revision": rev, "workspace_id": wid, "panels": state.panels}))
}

fn handle_workspace_save(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let name = non_empty_string(params, "name", "Custom Workspace");
    let wid = params
        .get("workspace_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| slug_id("ws", &name, state.revision));
    let rev = state.bump();
    let ws = json!({
        "id": wid,
        "name": name,
        "revision": rev,
        "builtin": false,
        "panels": state.panels
    });
    state.workspaces.insert(wid.clone(), ws.clone());
    json!({"revision": rev, "workspace": ws})
}

fn handle_panel_show(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let panel = str_arg(params, &["panel_kind", "panel_id", "instance_id"])
        .unwrap_or("program")
        .to_owned();
    state.panels.insert(panel.clone(), true);
    let rev = state.bump();
    state.record_event("ui.panels.show", json!({"panel": panel}));
    json!({"revision": rev, "panel": panel, "visible": true})
}

fn handle_panel_close(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let panel = str_arg(params, &["panel_instance_id", "panel_id", "panel_kind"])
        .unwrap_or("")
        .to_owned();
    if !panel.is_empty() {
        state.panels.insert(panel.clone(), false);
    }
    let rev = state.bump();
    state.record_event("ui.panels.close", json!({"panel": panel}));
    json!({"revision": rev, "panel": panel, "visible": false})
}

fn handle_dialog_open(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let dialog = non_empty_string(params, "dialog", "guide_presets");
    ensure_session_obj(&mut state.ui_session).insert("active_dialog".into(), json!(dialog));
    let rev = state.bump();
    json!({"revision": rev, "dialog": dialog, "open": true})
}

fn handle_guide_add(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let rev = state.bump();
    let gid = format!("guide_{rev}");
    let guide = json!({
        "id": gid,
        "monitor_id": non_empty_string(params, "monitor_id", "program"),
        "orientation": non_empty_string(params, "orientation", "horizontal"),
        "position": f64_arg(params, &["position"], 0.5),
        "coordinate_space": non_empty_string(params, "coordinate_space", "normalized")
    });
    state.guides.push(guide.clone());
    json!({"revision": rev, "guide": guide, "total_guides": state.guides.len()})
}

fn handle_guide_remove(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let monitor_id = opt_str(params, "monitor_id");
    let before = state.guides.len();
    if let Some(ids) = params.get("guide_ids").and_then(Value::as_array) {
        let targets: Vec<&str> = ids.iter().filter_map(Value::as_str).collect();
        state.guides.retain(|g| {
            g.get("id")
                .and_then(Value::as_str)
                .is_none_or(|id| !targets.contains(&id))
        });
    } else if let Some(mid) = monitor_id {
        state
            .guides
            .retain(|g| g.get("monitor_id").and_then(Value::as_str) != Some(mid));
    } else {
        state.guides.clear();
    }
    let removed = before.saturating_sub(state.guides.len());
    let rev = state.bump();
    json!({"revision": rev, "removed": removed, "remaining": state.guides.len()})
}

fn handle_guide_preset_save(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let name = non_empty_string(params, "name", "Guide Preset");
    let pid = params
        .get("preset_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| slug_id("guides", &name, state.revision));
    let entry = json!({
        "id": pid,
        "name": name,
        "monitor_id": non_empty_string(params, "monitor_id", "program"),
        "guides": state.guides
    });
    state.guide_presets.insert(pid.clone(), entry.clone());
    let rev = state.bump();
    json!({"revision": rev, "preset": entry})
}

fn handle_guide_preset_apply(state: &mut AppWorkspaceState, params: &Value) -> Result<Value> {
    let pid = str_arg(params, &["preset_id", "id"]).unwrap_or("");
    let preset = state
        .guide_presets
        .get(pid)
        .ok_or_else(DomainError::object_not_found)?;
    if let Some(arr) = preset.get("guides").and_then(Value::as_array) {
        state.guides = arr.clone();
    }
    let rev = state.bump();
    Ok(json!({"revision": rev, "preset_id": pid, "guide_count": state.guides.len()}))
}

fn handle_guide_preset_remove(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let pid = str_arg(params, &["preset_id", "id"]).unwrap_or("");
    let removed = !pid.is_empty() && state.guide_presets.remove(pid).is_some();
    let rev = state.bump();
    json!({"revision": rev, "preset_id": pid, "removed": removed})
}

fn handle_monitor_update(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let mid = non_empty_string(params, "monitor_id", "program");
    let mode = non_empty_string(params, "display_mode", "composite");
    let entry = json!({"display_mode": mode, "revision": state.revision + 1});
    if let Some(obj) = session_field_mut(&mut state.ui_session, "monitors").as_object_mut() {
        obj.insert(mid.clone(), entry.clone());
    }
    let rev = state.bump();
    json!({"revision": rev, "monitor_id": mid, "monitor": entry})
}

fn handle_monitor_overlay(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let mid = non_empty_string(params, "monitor_id", "program");
    let rulers = bool_arg(params, &["rulers_visible"], false);
    let entry = json!({"rulers_visible": rulers});
    if let Some(obj) = session_field_mut(&mut state.ui_session, "monitor_overlays").as_object_mut()
    {
        obj.insert(mid.clone(), entry.clone());
    }
    let rev = state.bump();
    json!({"revision": rev, "monitor_id": mid, "overlay": entry})
}

fn handle_comparison(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let cmp = json!({
        "reference": params.get("reference_asset_or_sequence_id").cloned().unwrap_or(Value::Null),
        "time": u64_arg(params, &["time"], 0),
        "display_mode": non_empty_string(params, "display_mode", "side_by_side")
    });
    ensure_session_obj(&mut state.ui_session).insert("comparison".into(), cmp.clone());
    let rev = state.bump();
    json!({"revision": rev, "comparison": cmp})
}

fn handle_host_open_asset(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let rev = state.bump();
    state.record_event(
        "ui.host.open_asset",
        json!({"action": opt_str(params, "host_action")}),
    );
    json!({"revision": rev, "requested": true, "host_action": non_empty_string(params, "host_action", "edit_original")})
}

fn handle_host_open_owned_location(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let location = non_empty_string(params, "location", "logs");
    let rev = state.bump();
    state.record_event("ui.host.open_owned_location", json!({"location": location}));
    json!({"revision": rev, "location": location, "requested": true, "path_disclosed": false})
}

fn handle_tool_select(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let tool = non_empty_string(params, "tool_id", "selection");
    ensure_session_obj(&mut state.ui_session).insert("tool_id".into(), json!(tool));
    let rev = state.bump();
    json!({"revision": rev, "tool_id": tool, "scope": str_arg(params, &["scope"]).unwrap_or("timeline")})
}

fn handle_session_inspect(state: &AppWorkspaceState, params: &Value) -> Value {
    json!({
        "session_id": non_empty_string(params, "session_id", "default"),
        "revision": state.revision,
        "panels": state.panels,
        "ui_session": state.ui_session,
        "guide_count": state.guides.len(),
        "event_count": state.ui_events.len()
    })
}

fn handle_session_close(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let sid = non_empty_string(params, "session_id", "default");
    let rev = state.bump();
    state.record_event("ui.session.close", json!({"session_id": sid}));
    json!({
        "revision": rev,
        "session_id": sid,
        "closed": true,
        "active_job_policy": non_empty_string(params, "active_job_policy", "keep_running")
    })
}
