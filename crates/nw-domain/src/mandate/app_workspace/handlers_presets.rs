//! Handlers for `labels.presets.*` and `presets.*` CRUD, import/export, apply & preview plans.

use serde_json::{Value, json};

use crate::{DomainError, Result};

use super::{
    AppWorkspaceState, bool_arg, non_empty_string, opt_str, slug_id, str_arg, str_vec, u64_arg,
};

pub(crate) fn handle(
    state: &mut AppWorkspaceState,
    id: &str,
    params: &Value,
) -> Option<Result<Value>> {
    let res = match id {
        "labels.presets.list" => Ok(handle_labels_list(state, params)),
        "labels.presets.import" => handle_labels_import(state, params),
        "labels.presets.export" => handle_labels_export(state, params),
        "labels.presets.remove" => handle_labels_remove(state, params),
        "presets.list" => Ok(handle_presets_list(state, params)),
        "presets.inspect" => handle_presets_inspect(state, params),
        "presets.save" => handle_presets_save(state, params),
        "presets.rename" => handle_presets_rename(state, params),
        "presets.favorite" => handle_presets_favorite(state, params),
        "presets.remove" => handle_presets_remove(state, params),
        "presets.apply" => Ok(handle_presets_apply(state, params)),
        "presets.import" => handle_presets_import(state, params),
        "presets.export" => handle_presets_export(state, params),
        "presets.preview_plan" => Ok(handle_presets_preview_plan(state, params)),
        _ => return None,
    };
    Some(res)
}

fn handle_labels_list(state: &AppWorkspaceState, params: &Value) -> Value {
    let q = str_arg(params, &["query"])
        .unwrap_or("")
        .to_ascii_lowercase();
    let items: Vec<&Value> = state
        .label_presets
        .values()
        .filter(|v| {
            q.is_empty()
                || v.get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|n| n.to_ascii_lowercase().contains(&q))
        })
        .collect();
    json!({"count": items.len(), "presets": items})
}

fn handle_labels_import(state: &mut AppWorkspaceState, params: &Value) -> Result<Value> {
    let name = non_empty_string(params, "name", "Imported Label Preset");
    let pid = params
        .get("preset_id")
        .or_else(|| params.get("id"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| slug_id("label", &name, state.revision));
    let policy = non_empty_string(params, "conflict_policy", "replace");
    if state.label_presets.contains_key(&pid) && policy == "error" {
        return Err(DomainError::new(
            "OBJECT_CONFLICT",
            format!("Label preset '{pid}' already exists"),
        ));
    }
    let colors = params
        .get("colors")
        .or_else(|| params.get("data").and_then(|d| d.get("colors")))
        .cloned()
        .unwrap_or_else(|| json!({"default": "#0891b2"}));
    let entry = json!({"id": pid, "name": name, "builtin": false, "colors": colors});
    state.label_presets.insert(pid.clone(), entry.clone());
    let rev = state.bump();
    Ok(json!({"revision": rev, "preset": entry}))
}

fn handle_labels_export(state: &AppWorkspaceState, params: &Value) -> Result<Value> {
    let pid = str_arg(params, &["preset_id", "id"]).unwrap_or("numera_default");
    let entry = state
        .label_presets
        .get(pid)
        .ok_or_else(DomainError::object_not_found)?;
    Ok(json!({
        "schema_version": 1,
        "format": "numera_label_preset",
        "preset": entry,
        "destination_grant": params.get("destination_grant").cloned().unwrap_or(Value::Null)
    }))
}

fn handle_labels_remove(state: &mut AppWorkspaceState, params: &Value) -> Result<Value> {
    let pid = str_arg(params, &["preset_id", "id"]).unwrap_or("");
    if pid.is_empty() {
        return Ok(json!({"removed": false, "reason": "no_preset_id"}));
    }
    if state
        .label_presets
        .get(pid)
        .and_then(|v| v.get("builtin"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return Err(DomainError::new(
            "VALIDATION_ERROR",
            "Built-in label presets cannot be removed",
        ));
    }
    let removed = state.label_presets.remove(pid).is_some();
    let rev = state.bump();
    Ok(json!({"revision": rev, "preset_id": pid, "removed": removed}))
}

fn handle_presets_list(state: &AppWorkspaceState, params: &Value) -> Value {
    let category = opt_str(params, "category");
    let q = str_arg(params, &["query"])
        .unwrap_or("")
        .to_ascii_lowercase();
    let items: Vec<&Value> = state
        .effect_presets
        .values()
        .filter(|v| {
            category.is_none_or(|c| v.get("category").and_then(Value::as_str) == Some(c))
                && (q.is_empty()
                    || v.get("name")
                        .and_then(Value::as_str)
                        .is_some_and(|n| n.to_ascii_lowercase().contains(&q)))
        })
        .collect();
    json!({"category": category, "count": items.len(), "presets": items})
}

fn handle_presets_inspect(state: &AppWorkspaceState, params: &Value) -> Result<Value> {
    let pid = str_arg(params, &["preset_id", "id"]).unwrap_or("");
    if pid.is_empty() {
        return Ok(json!({"preset": Value::Null, "count": state.effect_presets.len()}));
    }
    let preset = state
        .effect_presets
        .get(pid)
        .ok_or_else(DomainError::object_not_found)?;
    Ok(json!({"preset": preset, "resolved_available": true}))
}

fn handle_presets_save(state: &mut AppWorkspaceState, params: &Value) -> Result<Value> {
    let name = non_empty_string(params, "name", "Untitled Preset");
    let category = non_empty_string(params, "category", "export");
    let pid = params
        .get("preset_id")
        .or_else(|| params.get("id"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| slug_id("preset", &name, state.revision));
    let payload = params
        .get("typed_export_intent")
        .or_else(|| params.get("data"))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let entry = json!({
        "id": pid,
        "name": name,
        "category": category,
        "favorite": bool_arg(params, &["favorite"], false),
        "version": 1,
        "data": payload
    });
    state.effect_presets.insert(pid.clone(), entry.clone());
    let rev = state.bump();
    Ok(json!({"revision": rev, "preset": entry}))
}

fn handle_presets_rename(state: &mut AppWorkspaceState, params: &Value) -> Result<Value> {
    let pid = str_arg(params, &["preset_id", "id"]).unwrap_or("");
    let name = non_empty_string(params, "name", "Renamed Preset");
    if pid.is_empty() {
        return Ok(json!({"renamed": false}));
    }
    let entry = state
        .effect_presets
        .get_mut(pid)
        .ok_or_else(DomainError::object_not_found)?;
    entry["name"] = json!(name);
    let updated = entry.clone();
    let rev = state.bump();
    Ok(json!({"revision": rev, "preset": updated}))
}

fn handle_presets_favorite(state: &mut AppWorkspaceState, params: &Value) -> Result<Value> {
    let pid = str_arg(params, &["preset_id", "id"]).unwrap_or("");
    if pid.is_empty() {
        return Ok(json!({"updated": false}));
    }
    let favorite = bool_arg(params, &["favorite"], true);
    let entry = state
        .effect_presets
        .get_mut(pid)
        .ok_or_else(DomainError::object_not_found)?;
    entry["favorite"] = json!(favorite);
    let rev = state.bump();
    Ok(json!({"revision": rev, "preset_id": pid, "favorite": favorite}))
}

fn handle_presets_remove(state: &mut AppWorkspaceState, params: &Value) -> Result<Value> {
    let pid = str_arg(params, &["preset_id", "id"]).unwrap_or("");
    let removed = !pid.is_empty() && state.effect_presets.remove(pid).is_some();
    let rev = state.bump();
    Ok(json!({"revision": rev, "preset_id": pid, "removed": removed}))
}

fn handle_presets_apply(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let pid = non_empty_string(params, "preset_id", "default");
    let targets = str_vec(params, "target_ids");
    let rev = state.bump();
    state.record_event(
        "presets.apply",
        json!({"preset_id": pid, "targets": targets.len()}),
    );
    json!({
        "revision": rev,
        "preset_id": pid,
        "applied_targets": targets,
        "insert_policy": non_empty_string(params, "insert_policy", "append")
    })
}

fn handle_presets_import(state: &mut AppWorkspaceState, params: &Value) -> Result<Value> {
    let name = non_empty_string(params, "name", "Imported Preset");
    let category = non_empty_string(params, "category", "export");
    let pid = params
        .get("preset_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| slug_id("preset", &name, state.revision));
    let policy = non_empty_string(params, "conflict_policy", "replace");
    if state.effect_presets.contains_key(&pid) && policy == "error" {
        return Err(DomainError::new(
            "OBJECT_CONFLICT",
            format!("Preset '{pid}' already exists"),
        ));
    }
    let data = params.get("data").cloned().unwrap_or_else(|| json!({}));
    let entry = json!({"id": pid, "name": name, "category": category, "favorite": false, "version": 1, "data": data});
    state.effect_presets.insert(pid.clone(), entry.clone());
    let rev = state.bump();
    Ok(json!({"revision": rev, "imported": entry}))
}

fn handle_presets_export(state: &AppWorkspaceState, params: &Value) -> Result<Value> {
    let ids = str_vec(params, "preset_ids");
    let exported: Vec<&Value> = if ids.is_empty() {
        state.effect_presets.values().collect()
    } else {
        ids.iter()
            .filter_map(|id| state.effect_presets.get(id))
            .collect()
    };
    Ok(json!({
        "schema_version": 1,
        "format": "numera_presets",
        "count": exported.len(),
        "presets": exported
    }))
}

fn handle_presets_preview_plan(_state: &AppWorkspaceState, params: &Value) -> Value {
    let ids = str_vec(params, "preset_ids");
    json!({
        "plan_only": true,
        "preset_ids": ids,
        "width": u64_arg(params, &["width"], 240),
        "columns": u64_arg(params, &["columns"], 4),
        "frame_time": params.get("frame_time").cloned().unwrap_or(json!(0)),
        "lowering": "ffmpeg_shared_graph"
    })
}
