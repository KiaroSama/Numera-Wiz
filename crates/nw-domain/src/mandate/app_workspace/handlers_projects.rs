//! Handlers for `projects.*` lifecycle, checkpoints, history, recovery, templates & package plans.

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
        "projects.open" => Ok(handle_open(state, params)),
        "projects.close" => Ok(handle_close(state, params)),
        "projects.close_many" => Ok(handle_close_many(state, params)),
        "projects.save" => Ok(handle_save(state, params)),
        "projects.save_as" => Ok(handle_save_as(state, params)),
        "projects.save_copy" => Ok(handle_save_copy(state, params)),
        "projects.save_many" => Ok(handle_save_many(state, params)),
        "projects.revert" => Ok(handle_revert(state, params)),
        "projects.recover" => Ok(handle_recover(state, params)),
        "projects.recovery.list" => Ok(handle_recovery_list(state, params)),
        "projects.recovery.discard" => Ok(handle_recovery_discard(state, params)),
        "projects.checkpoints.create" => Ok(handle_checkpoint_create(state, params)),
        "projects.checkpoints.list" => Ok(handle_checkpoint_list(state, params)),
        "projects.checkpoints.status" => Ok(handle_checkpoint_status(state, params)),
        "projects.history.list" => Ok(handle_history_list(state, params)),
        "projects.undo" => Ok(handle_undo(state, params)),
        "projects.redo" => Ok(handle_redo(state, params)),
        "projects.settings.update" => Ok(handle_settings_update(state, params)),
        "projects.storage.update" => Ok(handle_storage_update(state, params)),
        "projects.ingest.update" => Ok(handle_ingest_update(state, params)),
        "projects.package_plan" => Ok(handle_package_plan(state, params)),
        "projects.export_subset" => Ok(handle_export_subset(state, params)),
        "projects.templates.list" => Ok(handle_templates_list(state, params)),
        "projects.templates.save" => Ok(handle_templates_save(state, params)),
        "projects.create_from_template" => handle_create_from_template(state, params),
        _ => return None,
    };
    Some(res)
}

fn ensure_project<'a>(state: &'a mut AppWorkspaceState, pid: &str) -> &'a mut Value {
    state.projects.entry(pid.to_owned()).or_insert_with(|| {
        json!({
            "project_id": pid,
            "name": pid,
            "open": true,
            "dirty": false,
            "saved_generation": 1,
            "revision": 1,
            "mode": "write",
            "settings": {},
            "storage": {},
            "ingest": {"enabled": false, "action": "copy"}
        })
    })
}

fn push_history(state: &mut AppWorkspaceState, pid: &str, action: &str) {
    let rev = state.revision;
    state
        .project_history
        .entry(pid.to_owned())
        .or_default()
        .push(
            json!({"transaction_id": format!("tx_{pid}_{rev}"), "action": action, "revision": rev}),
        );
    state
        .project_redo
        .entry(pid.to_owned())
        .or_default()
        .clear();
}

fn handle_open(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let pid = non_empty_string(params, "project_id", "proj_default");
    let mode = non_empty_string(params, "mode", "write");
    let proj = ensure_project(state, &pid);
    proj["open"] = json!(true);
    proj["mode"] = json!(mode);
    let snapshot = proj.clone();
    let rev = state.bump();
    json!({"revision": rev, "project": snapshot, "writer_lease": mode == "write"})
}

fn handle_close(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let pid = non_empty_string(params, "project_id", "proj_default");
    let policy = non_empty_string(params, "save_or_discard_policy", "save");
    if let Some(proj) = state.projects.get_mut(&pid) {
        if policy == "save" {
            let generation = proj
                .get("saved_generation")
                .and_then(Value::as_u64)
                .unwrap_or(0)
                + 1;
            proj["saved_generation"] = json!(generation);
        }
        proj["dirty"] = json!(false);
        proj["open"] = json!(false);
    }
    let rev = state.bump();
    json!({"revision": rev, "project_id": pid, "closed": true, "policy": policy})
}

fn handle_close_many(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let ids = str_vec(params, "project_ids");
    let policy = non_empty_string(params, "save_or_discard_policy", "save");
    let mut outcomes = Vec::new();
    for pid in &ids {
        if let Some(proj) = state.projects.get_mut(pid) {
            proj["open"] = json!(false);
            proj["dirty"] = json!(false);
        }
        outcomes.push(json!({"project_id": pid, "closed": true, "policy": policy}));
    }
    let rev = state.bump();
    json!({"revision": rev, "outcomes": outcomes})
}

fn handle_save(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let pid = non_empty_string(params, "project_id", "proj_default");
    let proj = ensure_project(state, &pid);
    let generation = proj
        .get("saved_generation")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        + 1;
    proj["saved_generation"] = json!(generation);
    proj["dirty"] = json!(false);
    let rev = state.bump();
    push_history(state, &pid, "projects.save");
    json!({"revision": rev, "project_id": pid, "saved_generation": generation, "dirty": false})
}

fn handle_save_as(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let src = non_empty_string(params, "project_id", "proj_default");
    let new_name = non_empty_string(params, "new_name", &format!("{src}_copy"));
    let new_id = params
        .get("new_project_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| slug_id("proj", &new_name, state.revision));
    let mut cloned = ensure_project(state, &src).clone();
    cloned["project_id"] = json!(new_id);
    cloned["name"] = json!(new_name);
    cloned["saved_generation"] = json!(1);
    cloned["dirty"] = json!(false);
    state.projects.insert(new_id.clone(), cloned.clone());
    let rev = state.bump();
    json!({"revision": rev, "project_id": new_id, "project": cloned})
}

fn handle_save_copy(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let src = non_empty_string(params, "project_id", "proj_default");
    let new_id = non_empty_string(params, "new_project_id", &format!("{src}_snapshot"));
    let mut copy = ensure_project(state, &src).clone();
    copy["project_id"] = json!(new_id);
    copy["copied_from"] = json!(src);
    state.projects.insert(new_id.clone(), copy.clone());
    let rev = state.bump();
    json!({"revision": rev, "source_project_id": src, "copy_project_id": new_id})
}

fn handle_save_many(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let ids = str_vec(params, "project_ids");
    let mut outcomes = Vec::new();
    for pid in ids {
        let proj = ensure_project(state, &pid);
        let generation = proj
            .get("saved_generation")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            + 1;
        proj["saved_generation"] = json!(generation);
        proj["dirty"] = json!(false);
        outcomes.push(json!({"project_id": pid, "saved_generation": generation, "status": "ok"}));
    }
    let rev = state.bump();
    json!({"revision": rev, "outcomes": outcomes, "partial_failure": false})
}

fn handle_revert(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let pid = non_empty_string(params, "project_id", "proj_default");
    let target_gen = u64_arg(params, &["saved_generation"], 1);
    let proj = ensure_project(state, &pid);
    proj["saved_generation"] = json!(target_gen);
    proj["dirty"] = json!(false);
    let rev = state.bump();
    push_history(state, &pid, "projects.revert");
    json!({"revision": rev, "project_id": pid, "reverted_to_generation": target_gen})
}

fn handle_recover(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let rid = str_arg(params, &["recovery_id", "project_id"]).unwrap_or("recovery_default");
    let candidate = state.recovery_candidates.remove(rid);
    let rev = state.bump();
    json!({
        "revision": rev,
        "recovery_id": rid,
        "recovered": candidate.is_some(),
        "candidate": candidate
    })
}

fn handle_recovery_list(state: &AppWorkspaceState, params: &Value) -> Value {
    let pid = opt_str(params, "project_id");
    let items: Vec<&Value> = state
        .recovery_candidates
        .values()
        .filter(|v| pid.is_none_or(|p| v.get("project_id").and_then(Value::as_str) == Some(p)))
        .collect();
    json!({"count": items.len(), "candidates": items, "cursor": Value::Null})
}

fn handle_recovery_discard(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let rid = str_arg(params, &["recovery_id"]).unwrap_or("");
    let discarded = !rid.is_empty() && state.recovery_candidates.remove(rid).is_some();
    let rev = state.bump();
    json!({"revision": rev, "recovery_id": rid, "discarded": discarded})
}

fn handle_checkpoint_create(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let pid = non_empty_string(params, "project_id", "proj_default");
    let rev = state.bump();
    let list = state.project_checkpoints.entry(pid.clone()).or_default();
    let seq = list.len() as u64 + 1;
    let cp = json!({
        "checkpoint_id": format!("cp_{pid}_{seq}"),
        "project_id": pid,
        "revision": rev,
        "sequence": seq,
        "kind": "manual"
    });
    list.push(cp.clone());
    json!({"revision": rev, "checkpoint": cp})
}

fn handle_checkpoint_list(state: &AppWorkspaceState, params: &Value) -> Value {
    let pid = non_empty_string(params, "project_id", "proj_default");
    let items = state
        .project_checkpoints
        .get(&pid)
        .cloned()
        .unwrap_or_default();
    json!({"project_id": pid, "count": items.len(), "checkpoints": items, "cursor": Value::Null})
}

fn handle_checkpoint_status(state: &AppWorkspaceState, params: &Value) -> Value {
    let pid = non_empty_string(params, "project_id", "proj_default");
    let items = state.project_checkpoints.get(&pid);
    let last = items.and_then(|v| v.last()).cloned().unwrap_or(Value::Null);
    json!({
        "project_id": pid,
        "autosave_enabled": state.settings.get("autosave.enabled").cloned().unwrap_or(json!(true)),
        "checkpoint_count": items.map_or(0, Vec::len),
        "last_checkpoint": last,
        "pending_failure": Value::Null
    })
}

fn handle_history_list(state: &AppWorkspaceState, params: &Value) -> Value {
    let pid = non_empty_string(params, "project_id", "proj_default");
    let items = state.project_history.get(&pid).cloned().unwrap_or_default();
    let redo_count = state.project_redo.get(&pid).map_or(0, Vec::len);
    json!({"project_id": pid, "count": items.len(), "redo_count": redo_count, "entries": items, "cursor": Value::Null})
}

fn handle_undo(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let pid = non_empty_string(params, "project_id", "proj_default");
    let Some(tx) = state.project_history.entry(pid.clone()).or_default().pop() else {
        return json!({"project_id": pid, "undone": false, "revision": state.revision});
    };
    state
        .project_redo
        .entry(pid.clone())
        .or_default()
        .push(tx.clone());
    let rev = state.bump();
    json!({"project_id": pid, "undone": true, "revision": rev, "transaction": tx})
}

fn handle_redo(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let pid = non_empty_string(params, "project_id", "proj_default");
    let Some(tx) = state.project_redo.entry(pid.clone()).or_default().pop() else {
        return json!({"project_id": pid, "redone": false, "revision": state.revision});
    };
    state
        .project_history
        .entry(pid.clone())
        .or_default()
        .push(tx.clone());
    let rev = state.bump();
    json!({"project_id": pid, "redone": true, "revision": rev, "transaction": tx})
}

fn handle_settings_update(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let pid = non_empty_string(params, "project_id", "proj_default");
    let patch = params
        .get("settings")
        .cloned()
        .unwrap_or_else(|| params.clone());
    let proj = ensure_project(state, &pid);
    proj["settings"] = patch.clone();
    proj["dirty"] = json!(true);
    let rev = state.bump();
    push_history(state, &pid, "projects.settings.update");
    json!({"revision": rev, "project_id": pid, "settings": patch, "unsupported_donor_fields": []})
}

fn handle_storage_update(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let pid = non_empty_string(params, "project_id", "proj_default");
    let storage = params
        .get("storage")
        .cloned()
        .unwrap_or_else(|| params.clone());
    let proj = ensure_project(state, &pid);
    proj["storage"] = storage.clone();
    let rev = state.bump();
    push_history(state, &pid, "projects.storage.update");
    json!({"revision": rev, "project_id": pid, "storage": storage, "existing_artifacts_preserved": true})
}

fn handle_ingest_update(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let pid = non_empty_string(params, "project_id", "proj_default");
    let ingest = json!({
        "enabled": bool_arg(params, &["enabled"], false),
        "action": non_empty_string(params, "action", "copy")
    });
    let proj = ensure_project(state, &pid);
    proj["ingest"] = ingest.clone();
    let rev = state.bump();
    push_history(state, &pid, "projects.ingest.update");
    json!({"revision": rev, "project_id": pid, "ingest": ingest})
}

fn handle_package_plan(state: &AppWorkspaceState, params: &Value) -> Value {
    let pid = non_empty_string(params, "project_id", "proj_default");
    let mode = non_empty_string(params, "mode", "collect");
    let sequences = str_vec(params, "sequence_ids");
    json!({
        "plan_only": true,
        "project_id": pid,
        "revision": state.revision,
        "mode": mode,
        "sequence_ids": sequences,
        "referenced_media_count": 0,
        "estimated_bytes": 0,
        "handles_frames": u64_arg(params, &["handles_frames"], 24),
        "warnings": []
    })
}

fn handle_export_subset(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let pid = non_empty_string(params, "project_id", "proj_default");
    let items = str_vec(params, "item_ids");
    let rev = state.bump();
    json!({
        "revision": rev,
        "source_project_id": pid,
        "subset_format": "nwiz",
        "item_ids": items,
        "dependency_policy": non_empty_string(params, "dependency_policy", "include_referenced")
    })
}

fn handle_templates_list(state: &AppWorkspaceState, params: &Value) -> Value {
    let q = str_arg(params, &["query"])
        .unwrap_or("")
        .to_ascii_lowercase();
    let items: Vec<&Value> = state
        .project_templates
        .values()
        .filter(|v| {
            q.is_empty()
                || v.get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|n| n.to_ascii_lowercase().contains(&q))
        })
        .collect();
    json!({"count": items.len(), "templates": items, "cursor": Value::Null})
}

fn handle_templates_save(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let name = non_empty_string(params, "name", "Project Template");
    let tid = params
        .get("template_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| slug_id("tpl", &name, state.revision));
    let entry = json!({
        "id": tid,
        "name": name,
        "builtin": false,
        "source_project_id": opt_str(params, "project_id"),
        "include_asset_policy": non_empty_string(params, "include_asset_policy", "none"),
        "dependencies": []
    });
    state.project_templates.insert(tid.clone(), entry.clone());
    let rev = state.bump();
    json!({"revision": rev, "template": entry})
}

fn handle_create_from_template(state: &mut AppWorkspaceState, params: &Value) -> Result<Value> {
    let tid = non_empty_string(params, "template_id", "numera_demo");
    let tpl = state
        .project_templates
        .get(&tid)
        .cloned()
        .ok_or_else(DomainError::object_not_found)?;
    let new_id = params
        .get("new_project_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| slug_id("proj", &tid, state.revision));
    let proj = json!({
        "project_id": new_id,
        "name": tpl.get("name").cloned().unwrap_or(json!(new_id)),
        "template_id": tid,
        "open": true,
        "dirty": false,
        "saved_generation": 1
    });
    state.projects.insert(new_id.clone(), proj.clone());
    let rev = state.bump();
    Ok(json!({"revision": rev, "project": proj}))
}
