//! Handlers for app, help, doctor, internal, search, settings, cache, bins & jobs.

use serde_json::{Value, json};

use crate::{DomainError, Result};

use super::{
    AppWorkspaceState, bool_arg, default_settings, non_empty_string, opt_str, slug_id, str_arg,
    str_vec, u64_arg,
};

pub(crate) fn handle(
    state: &mut AppWorkspaceState,
    id: &str,
    params: &Value,
) -> Option<Result<Value>> {
    let res = match id {
        "app.about" => Ok(handle_about(params)),
        "help.links.inspect" => Ok(handle_help_links(params)),
        "doctor.metrics" => Ok(handle_doctor_metrics(state, params)),
        "doctor.report" => Ok(handle_doctor_report(state, params)),
        "internal.trim_clock.advance" => Ok(handle_trim_clock(state, params)),
        "search.query" => Ok(handle_search_query(state, params)),
        "settings.get" => Ok(handle_settings_get(state, params)),
        "settings.schema" => Ok(handle_settings_schema(params)),
        "settings.update" => handle_settings_update(state, params),
        "settings.reset" => Ok(handle_settings_reset(state, params)),
        "cache.inspect" => Ok(handle_cache_inspect(state, params)),
        "cache.prune" => Ok(handle_cache_prune(state, params)),
        "bins.add_from_items" => Ok(handle_bins_add_from_items(state, params)),
        "bins.update" => handle_bins_update(state, params),
        "bins.remove" => handle_bins_remove(state, params),
        "bins.search.add" => Ok(handle_bins_search_add(state, params)),
        "bins.search.update" => handle_bins_search_update(state, params),
        "jobs.dispatch.update" => Ok(handle_jobs_dispatch_update(state, params)),
        "jobs.history.hide" => handle_jobs_history_hide(state, params),
        "jobs.priority.update" => Ok(handle_jobs_priority_update(state, params)),
        "jobs.retry_plan" => Ok(handle_jobs_retry_plan(state, params)),
        _ => return None,
    };
    Some(res)
}

fn handle_about(params: &Value) -> Value {
    let include_licenses = bool_arg(params, &["include_licenses"], true);
    let mut out = json!({
        "product": "Numera Wiz",
        "version": env!("CARGO_PKG_VERSION"),
        "edition": "2024",
        "license": "GPL-3.0-or-later",
        "repository": "https://github.com/KiaroSama/Numera-Wiz",
        "build_identity": format!("numera-wiz-{}", env!("CARGO_PKG_VERSION")),
        "command_slice": "app_workspace"
    });
    if include_licenses {
        out["attributions"] = json!([
            {"component": "Numera Wiz", "license": "GPL-3.0-or-later"},
            {"component": "serde / serde_json", "license": "MIT OR Apache-2.0"},
            {"component": "schemars", "license": "MIT"}
        ]);
    }
    out
}

fn handle_help_links(params: &Value) -> Value {
    let purpose = non_empty_string(params, "purpose", "community");
    let url = match purpose.as_str() {
        "repository" | "source" => "https://github.com/KiaroSama/Numera-Wiz",
        "issues" | "bugs" => "https://github.com/KiaroSama/Numera-Wiz/issues",
        "docs" | "documentation" => "https://github.com/KiaroSama/Numera-Wiz#readme",
        _ => "https://github.com/KiaroSama/Numera-Wiz/discussions",
    };
    json!({
        "purpose": purpose,
        "product": non_empty_string(params, "product", "numera_wiz"),
        "url": url,
        "open_action_required": true
    })
}

fn handle_doctor_metrics(state: &AppWorkspaceState, params: &Value) -> Value {
    let scope = non_empty_string(params, "scope", "application");
    let cache_bytes: u64 = state.cache_entries.values().copied().sum();
    json!({
        "scope": scope,
        "bounded_window": params.get("bounded_window").cloned().unwrap_or(json!("session")),
        "observed": {
            "state_revision": state.revision,
            "open_projects": state.projects.len(),
            "bins": state.bins.len(),
            "search_bins": state.search_bins.len(),
            "presets": state.effect_presets.len(),
            "label_presets": state.label_presets.len(),
            "cache_entries": state.cache_entries.len(),
            "cache_bytes": cache_bytes,
            "leased_cache_entries": state.cache_leases.len(),
            "ui_events_buffered": state.ui_events.len()
        },
        "unknown": ["host_gpu_vram_free", "host_disk_iops", "process_rss_bytes"]
    })
}

fn handle_doctor_report(state: &AppWorkspaceState, params: &Value) -> Value {
    let include_paths = bool_arg(params, &["include_paths"], false);
    let redact = bool_arg(params, &["redact"], true);
    json!({
        "status": "ok",
        "redacted": redact,
        "include_paths": include_paths,
        "scope": str_arg(params, &["scope"]).unwrap_or("all"),
        "components": [
            {"id": "nw-domain", "status": "available", "version": env!("CARGO_PKG_VERSION")},
            {"id": "app_workspace_state", "status": "available", "schema_version": state.schema_version}
        ],
        "unknown": ["hardware_encoder_probe", "display_color_profile"]
    })
}

fn handle_trim_clock(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let session_id = non_empty_string(params, "session_id", "default");
    let requested = u64_arg(params, &["monotonic_clock_tick", "tick"], 0);
    let current = state
        .trim_clock_ticks
        .get(&session_id)
        .copied()
        .unwrap_or(0);
    let next = if requested > current {
        requested
    } else {
        current.saturating_add(1)
    };
    state.trim_clock_ticks.insert(session_id.clone(), next);
    let rev = state.bump();
    json!({
        "session_id": session_id,
        "preview_generation": u64_arg(params, &["preview_generation"], next),
        "monotonic_clock_tick": next,
        "revision": rev
    })
}

fn handle_search_query(state: &AppWorkspaceState, params: &Value) -> Value {
    let query = str_arg(params, &["query", "text"])
        .unwrap_or("")
        .to_ascii_lowercase();
    let scope = non_empty_string(params, "scope", "assets");
    let limit = u64_arg(params, &["limit"], 50).min(200) as usize;
    let mut results = Vec::new();
    let matches =
        |haystack: &str| query.is_empty() || haystack.to_ascii_lowercase().contains(&query);
    if scope == "assets" || scope == "bins" || scope == "all" {
        for (id, val) in &state.bins {
            let name = val.get("name").and_then(Value::as_str).unwrap_or(id);
            if matches(id) || matches(name) {
                results.push(json!({"kind": "bin", "id": id, "label": name}));
            }
        }
        for (id, val) in &state.search_bins {
            let name = val.get("name").and_then(Value::as_str).unwrap_or(id);
            if matches(id) || matches(name) {
                results.push(json!({"kind": "search_bin", "id": id, "label": name}));
            }
        }
        for (id, val) in &state.effect_presets {
            let name = val.get("name").and_then(Value::as_str).unwrap_or(id);
            if matches(id) || matches(name) {
                results.push(json!({"kind": "preset", "id": id, "label": name}));
            }
        }
    }
    if scope == "projects" || scope == "all" {
        for (id, val) in &state.projects {
            let name = val.get("name").and_then(Value::as_str).unwrap_or(id);
            if matches(id) || matches(name) {
                results.push(json!({"kind": "project", "id": id, "label": name}));
            }
        }
    }
    results.truncate(limit);
    json!({
        "search_id": format!("search_{}", state.revision),
        "scope": scope,
        "query": query,
        "total": results.len(),
        "results": results,
        "cursor": Value::Null
    })
}

fn handle_settings_schema(params: &Value) -> Value {
    let category = opt_str(params, "category");
    let defaults = default_settings();
    let fields: Vec<Value> = defaults
        .into_iter()
        .filter(|(k, _)| category.is_none_or(|c| k.starts_with(c)))
        .map(|(k, default_val)| {
            let cat = k.split('.').next().unwrap_or("general");
            let ty = if default_val.is_boolean() {
                "boolean"
            } else if default_val.is_number() {
                "number"
            } else {
                "string"
            };
            json!({
                "key": k,
                "category": cat,
                "type": ty,
                "default": default_val,
                "restart_required": k == "appearance.locale"
            })
        })
        .collect();
    json!({
        "schema_version": 1,
        "category": category,
        "fields": fields
    })
}

fn handle_settings_get(state: &AppWorkspaceState, params: &Value) -> Value {
    let defaults = default_settings();
    let requested = str_vec(params, "keys");
    let mut values = serde_json::Map::new();
    let mut provenance = serde_json::Map::new();
    for (k, v) in &state.settings {
        if requested.is_empty() || requested.iter().any(|r| r == k) {
            values.insert(k.clone(), v.clone());
            let source = if defaults.get(k) == Some(v) {
                "default"
            } else {
                "user"
            };
            provenance.insert(k.clone(), json!(source));
        }
    }
    json!({
        "profile_id": non_empty_string(params, "profile_id", "default"),
        "revision": state.revision,
        "values": values,
        "provenance": provenance
    })
}

fn handle_settings_update(state: &mut AppWorkspaceState, params: &Value) -> Result<Value> {
    let changes = params
        .get("changes")
        .and_then(Value::as_object)
        .or_else(|| params.get("values").and_then(Value::as_object));
    let Some(map) = changes else {
        return Err(DomainError::new(
            "VALIDATION_ERROR",
            "settings.update requires a 'changes' object",
        )
        .field("changes"));
    };
    let declared = default_settings();
    let mut applied = Vec::new();
    for (key, value) in map {
        if key.trim().is_empty() || key.len() > 128 {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                format!("Invalid settings key '{key}'"),
            ));
        }
        if let Some(default_val) = declared.get(key) {
            let valid_type = (default_val.is_boolean() && value.is_boolean())
                || (default_val.is_number() && value.is_number())
                || (default_val.is_string() && value.is_string());
            if !valid_type {
                return Err(DomainError::new(
                    "VALIDATION_ERROR",
                    format!("Type mismatch for setting '{key}'"),
                )
                .field(key));
            }
        }
        state.settings.insert(key.clone(), value.clone());
        applied.push(key.clone());
    }
    let rev = state.bump();
    state.record_event("settings.update", json!({"keys": applied}));
    Ok(json!({
        "profile_id": non_empty_string(params, "profile_id", "default"),
        "revision": rev,
        "updated_keys": applied,
        "values": state.settings
    }))
}

fn handle_settings_reset(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let defaults = default_settings();
    let keys = str_vec(params, "keys");
    let cats = str_vec(params, "categories");
    let mut reset_keys = Vec::new();
    if keys.is_empty() && cats.is_empty() {
        for (k, v) in &defaults {
            state.settings.insert(k.clone(), v.clone());
            reset_keys.push(k.clone());
        }
    } else {
        for (k, v) in &defaults {
            let match_key = keys.iter().any(|item| item == k);
            let match_cat = cats.iter().any(|cat| k.starts_with(cat));
            if match_key || match_cat {
                state.settings.insert(k.clone(), v.clone());
                reset_keys.push(k.clone());
            }
        }
    }
    let rev = state.bump();
    state.record_event("settings.reset", json!({"keys": reset_keys}));
    json!({
        "profile_id": non_empty_string(params, "profile_id", "default"),
        "revision": rev,
        "reset_keys": reset_keys
    })
}

fn handle_cache_inspect(state: &AppWorkspaceState, params: &Value) -> Value {
    let kind = opt_str(params, "kind");
    let mut total_bytes = 0u64;
    let mut leased_bytes = 0u64;
    let mut eligible_bytes = 0u64;
    let mut entries = Vec::new();
    for (key, bytes) in &state.cache_entries {
        if kind.is_some_and(|k| !key.starts_with(k)) {
            continue;
        }
        let leased = state.cache_leases.contains(key);
        total_bytes = total_bytes.saturating_add(*bytes);
        if leased {
            leased_bytes = leased_bytes.saturating_add(*bytes);
        } else {
            eligible_bytes = eligible_bytes.saturating_add(*bytes);
        }
        entries.push(json!({"key": key, "bytes": bytes, "leased": leased}));
    }
    json!({
        "kind": kind,
        "total_bytes": total_bytes,
        "leased_bytes": leased_bytes,
        "eligible_eviction_bytes": eligible_bytes,
        "entry_count": entries.len(),
        "entries": entries,
        "max_bytes": state.settings.get("cache.max_bytes").cloned().unwrap_or(json!(10_737_418_240u64))
    })
}

fn handle_cache_prune(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let kinds = str_vec(params, "kinds");
    let unused_only = bool_arg(params, &["unused_only"], true);
    let mut removed = Vec::new();
    let mut preserved_leased = Vec::new();
    let mut reclaimed_bytes = 0u64;
    let keys: Vec<String> = state.cache_entries.keys().cloned().collect();
    for key in keys {
        let kind_ok = kinds.is_empty() || kinds.iter().any(|k| key.starts_with(k));
        if !kind_ok {
            continue;
        }
        if state.cache_leases.contains(&key) {
            preserved_leased.push(key);
            continue;
        }
        if (!unused_only || !state.cache_leases.contains(&key))
            && let Some(bytes) = state.cache_entries.remove(&key)
        {
            reclaimed_bytes = reclaimed_bytes.saturating_add(bytes);
            removed.push(key);
        }
    }
    let rev = state.bump();
    state.record_event("cache.prune", json!({"removed_count": removed.len()}));
    json!({
        "revision": rev,
        "removed": removed,
        "preserved_leased": preserved_leased,
        "reclaimed_bytes": reclaimed_bytes,
        "remaining_entries": state.cache_entries.len()
    })
}

fn handle_bins_add_from_items(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let name = non_empty_string(params, "name", "New Bin");
    let bin_id = params
        .get("bin_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| slug_id("bin", &name, state.revision));
    let items = str_vec(params, "item_ids");
    let entry = json!({
        "id": bin_id,
        "name": name,
        "parent_bin_id": params.get("parent_bin_id").cloned().unwrap_or(Value::Null),
        "item_ids": items
    });
    state.bins.insert(bin_id.clone(), entry.clone());
    let rev = state.bump();
    json!({"revision": rev, "bin": entry})
}

fn handle_bins_update(state: &mut AppWorkspaceState, params: &Value) -> Result<Value> {
    let bin_id = str_arg(params, &["bin_id", "id"]).unwrap_or("");
    if bin_id.is_empty() {
        return Ok(json!({"updated": false}));
    }
    let name = non_empty_string(params, "name", "Bin");
    let entry = state
        .bins
        .get_mut(bin_id)
        .ok_or_else(DomainError::object_not_found)?;
    entry["name"] = json!(name);
    let updated = entry.clone();
    let rev = state.bump();
    Ok(json!({"revision": rev, "bin": updated}))
}

fn handle_bins_remove(state: &mut AppWorkspaceState, params: &Value) -> Result<Value> {
    let bin_id = str_arg(params, &["bin_id", "id"]).unwrap_or("");
    let removed = !bin_id.is_empty()
        && (state.search_bins.remove(bin_id).is_some() || state.bins.remove(bin_id).is_some());
    let rev = state.bump();
    Ok(json!({
        "revision": rev,
        "bin_id": bin_id,
        "removed": removed,
        "preserve_assets": bool_arg(params, &["preserve_assets"], true)
    }))
}

fn handle_bins_search_add(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let name = non_empty_string(params, "name", "Search Bin");
    let bin_id = params
        .get("bin_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| slug_id("sbin", &name, state.revision));
    let query = params
        .get("typed_query")
        .or_else(|| params.get("query"))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let entry = json!({"id": bin_id, "name": name, "typed_query": query});
    state.search_bins.insert(bin_id.clone(), entry.clone());
    let rev = state.bump();
    json!({"revision": rev, "search_bin": entry})
}

fn handle_bins_search_update(state: &mut AppWorkspaceState, params: &Value) -> Result<Value> {
    let bin_id = str_arg(params, &["bin_id", "id"]).unwrap_or("");
    if bin_id.is_empty() {
        return Ok(json!({"updated": false}));
    }
    let entry = state
        .search_bins
        .get_mut(bin_id)
        .ok_or_else(DomainError::object_not_found)?;
    if let Some(name) = opt_str(params, "name") {
        entry["name"] = json!(name);
    }
    if let Some(q) = params.get("typed_query").or_else(|| params.get("query")) {
        entry["typed_query"] = q.clone();
    }
    let updated = entry.clone();
    let rev = state.bump();
    Ok(json!({"revision": rev, "search_bin": updated}))
}

fn handle_jobs_dispatch_update(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let qid = non_empty_string(params, "queue_id", "default");
    let enabled = bool_arg(params, &["dispatch_enabled"], true);
    let queue =
        json!({"queue_id": qid, "dispatch_enabled": enabled, "revision": state.revision + 1});
    state.job_queues.insert(qid.clone(), queue.clone());
    let rev = state.bump();
    json!({"revision": rev, "queue": queue})
}

fn handle_jobs_history_hide(state: &mut AppWorkspaceState, params: &Value) -> Result<Value> {
    let jid = non_empty_string(params, "job_id", "");
    if jid.is_empty() {
        return Ok(json!({"hidden": false}));
    }
    let entry = state
        .jobs
        .entry(jid.clone())
        .or_insert_with(|| json!({"job_id": jid, "state": "completed"}));
    if bool_arg(params, &["terminal_only"], true) {
        let st = entry
            .get("state")
            .and_then(Value::as_str)
            .unwrap_or("completed");
        if matches!(st, "queued" | "running") {
            return Err(DomainError::new(
                "INVALID_JOB_TRANSITION",
                "Cannot hide non-terminal job while terminal_only=true",
            ));
        }
    }
    entry["hidden"] = json!(true);
    let rev = state.bump();
    Ok(json!({"revision": rev, "job_id": jid, "hidden": true, "receipt_retained": true}))
}

fn handle_jobs_priority_update(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let jid = non_empty_string(params, "job_id", "job_default");
    let prio = params
        .get("position_or_priority")
        .or_else(|| params.get("priority"))
        .cloned()
        .unwrap_or(json!(0));
    let entry = state
        .jobs
        .entry(jid.clone())
        .or_insert_with(|| json!({"job_id": jid, "state": "queued"}));
    entry["priority"] = prio.clone();
    let rev = state.bump();
    json!({"revision": rev, "job_id": jid, "priority": prio})
}

fn handle_jobs_retry_plan(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let prior = non_empty_string(params, "prior_job_id", "unknown");
    let rev = state.bump();
    let next_id = format!("job_retry_{rev}");
    state.jobs.insert(
        next_id.clone(),
        json!({"job_id": next_id, "prior_job_id": prior, "state": "planned", "hidden": false}),
    );
    json!({
        "revision": rev,
        "prior_job_id": prior,
        "new_job_id": next_id,
        "prior_mutated": false
    })
}
