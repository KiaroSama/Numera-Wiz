//! Handlers for `shortcuts.*` integrated with `nw_domain::shortcuts::DEFAULTS`.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::{DomainError, Result, shortcuts::DEFAULTS};

use super::{AppWorkspaceState, bool_arg, non_empty_string, opt_str, slug_id, str_arg};

pub(crate) fn handle(
    state: &mut AppWorkspaceState,
    id: &str,
    params: &Value,
) -> Option<Result<Value>> {
    let res = match id {
        "shortcuts.list" => Ok(handle_list(state, params)),
        "shortcuts.inspect" => Ok(handle_inspect(state, params)),
        "shortcuts.update" => handle_update(state, params),
        "shortcuts.remove" => Ok(handle_remove(state, params)),
        "shortcuts.resolve" => Ok(handle_resolve(state, params)),
        "shortcuts.for_key" => Ok(handle_for_key(state, params)),
        "shortcuts.conflicts" => Ok(handle_conflicts(state, params)),
        "shortcuts.audit" => Ok(handle_audit(state, params)),
        "shortcuts.history.undo" => Ok(handle_undo(state)),
        "shortcuts.history.redo" => Ok(handle_redo(state)),
        "shortcuts.presets.list" => Ok(handle_presets_list(state)),
        "shortcuts.presets.save" => Ok(handle_presets_save(state, params)),
        "shortcuts.presets.apply" => handle_presets_apply(state, params),
        "shortcuts.presets.import" => Ok(handle_presets_import(state, params)),
        "shortcuts.presets.export" => handle_presets_export(state, params),
        "shortcuts.presets.remove" => handle_presets_remove(state, params),
        _ => return None,
    };
    Some(res)
}

fn effective_bindings(state: &AppWorkspaceState) -> Vec<Value> {
    let mut rows = Vec::with_capacity(DEFAULTS.len() + state.shortcut_overrides.len());
    let mut seen = std::collections::BTreeSet::new();
    for entry in DEFAULTS {
        let cmd_id = entry
            .canonical_command
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{:?}", entry.action).to_ascii_lowercase());
        seen.insert(cmd_id.clone());
        let default_chord = entry.chord.label();
        let chord = state
            .shortcut_overrides
            .get(&cmd_id)
            .cloned()
            .unwrap_or(default_chord.clone());
        rows.push(json!({
            "command_id": cmd_id,
            "label": entry.label,
            "scope": format!("{:?}", entry.scope).to_ascii_lowercase(),
            "chord": chord,
            "default_chord": default_chord,
            "overridden": state.shortcut_overrides.contains_key(&cmd_id),
            "browser_alternative": entry.browser_alternative.map(|c| c.label())
        }));
    }
    for (cmd_id, chord) in &state.shortcut_overrides {
        if !seen.contains(cmd_id) {
            rows.push(json!({
                "command_id": cmd_id,
                "label": cmd_id,
                "scope": "custom",
                "chord": chord,
                "default_chord": Value::Null,
                "overridden": true,
                "browser_alternative": Value::Null
            }));
        }
    }
    rows
}

fn detect_conflicts(state: &AppWorkspaceState) -> Vec<Value> {
    let mut by_chord: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for row in effective_bindings(state) {
        let chord = row.get("chord").and_then(Value::as_str).unwrap_or("");
        if chord.is_empty() {
            continue;
        }
        let cmd = row.get("command_id").and_then(Value::as_str).unwrap_or("");
        let scope = row
            .get("scope")
            .and_then(Value::as_str)
            .unwrap_or("project");
        by_chord
            .entry(chord.to_ascii_lowercase())
            .or_default()
            .push((cmd.to_owned(), scope.to_owned()));
    }
    let mut conflicts = Vec::new();
    for (chord, bindings) in by_chord {
        if bindings.len() < 2 {
            continue;
        }
        let scopes_overlap = bindings
            .iter()
            .any(|(_, s)| s == "project" || s == "custom")
            || bindings
                .iter()
                .map(|(_, s)| s.as_str())
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                < bindings.len();
        if scopes_overlap {
            let commands: Vec<String> = bindings.iter().map(|(c, _)| c.clone()).collect();
            conflicts.push(json!({"chord": chord, "commands": commands}));
        }
    }
    conflicts
}

fn handle_list(state: &AppWorkspaceState, params: &Value) -> Value {
    let q = str_arg(params, &["query"])
        .unwrap_or("")
        .to_ascii_lowercase();
    let assigned_only = params.get("assigned").and_then(Value::as_bool);
    let bindings: Vec<Value> = effective_bindings(state)
        .into_iter()
        .filter(|row| {
            let cmd = row.get("command_id").and_then(Value::as_str).unwrap_or("");
            let lbl = row.get("label").and_then(Value::as_str).unwrap_or("");
            let chord = row.get("chord").and_then(Value::as_str).unwrap_or("");
            let matches_q = q.is_empty()
                || cmd.to_ascii_lowercase().contains(&q)
                || lbl.to_ascii_lowercase().contains(&q);
            let matches_assigned = assigned_only.is_none_or(|flag| flag == !chord.is_empty());
            matches_q && matches_assigned
        })
        .collect();
    json!({
        "profile_id": non_empty_string(params, "profile_id", "numera_default"),
        "revision": state.revision,
        "count": bindings.len(),
        "bindings": bindings
    })
}

fn handle_inspect(state: &AppWorkspaceState, params: &Value) -> Value {
    let cmd_id = str_arg(params, &["command_id", "id"]).unwrap_or("");
    let matched: Vec<Value> = effective_bindings(state)
        .into_iter()
        .filter(|row| row.get("command_id").and_then(Value::as_str) == Some(cmd_id))
        .collect();
    json!({
        "profile_id": non_empty_string(params, "profile_id", "numera_default"),
        "command_id": cmd_id,
        "found": !matched.is_empty(),
        "bindings": matched
    })
}

fn handle_update(state: &mut AppWorkspaceState, params: &Value) -> Result<Value> {
    let cmd_id = non_empty_string(params, "command_id", "");
    let chord = non_empty_string(params, "chord", "");
    if cmd_id.is_empty() || chord.is_empty() {
        return Ok(json!({"updated": false, "reason": "missing_command_or_chord"}));
    }
    let policy = non_empty_string(params, "conflict_policy", "allow");
    let prev = state.shortcut_overrides.clone();
    state
        .shortcut_overrides
        .insert(cmd_id.clone(), chord.clone());
    let conflicts = detect_conflicts(state);
    if policy == "reject" && !conflicts.is_empty() {
        state.shortcut_overrides = prev;
        return Err(DomainError::new(
            "SHORTCUT_CONFLICT",
            format!("Assigning '{chord}' to '{cmd_id}' introduces a shortcut conflict"),
        ));
    }
    state.shortcut_undo.push(prev);
    state.shortcut_redo.clear();
    let rev = state.bump();
    Ok(json!({
        "revision": rev,
        "command_id": cmd_id,
        "chord": chord,
        "conflicts": conflicts
    }))
}

fn handle_remove(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let cmd_id = non_empty_string(params, "command_id", "");
    if !cmd_id.is_empty() {
        state.shortcut_undo.push(state.shortcut_overrides.clone());
        state.shortcut_redo.clear();
        // Set empty override so default bindings stay cleared rather than reverting.
        state
            .shortcut_overrides
            .insert(cmd_id.clone(), String::new());
    }
    let rev = state.bump();
    json!({"revision": rev, "command_id": cmd_id, "cleared": !cmd_id.is_empty()})
}

fn handle_resolve(state: &AppWorkspaceState, params: &Value) -> Value {
    if bool_arg(params, &["text_input_focus"], false) {
        return json!({"resolved": false, "reason": "text_input_focus", "command_id": Value::Null});
    }
    let chord = str_arg(params, &["chord"])
        .unwrap_or("")
        .to_ascii_lowercase();
    let matched = effective_bindings(state).into_iter().find(|row| {
        row.get("chord")
            .and_then(Value::as_str)
            .is_some_and(|c| !c.is_empty() && c.to_ascii_lowercase() == chord)
    });
    match matched {
        Some(row) => json!({"resolved": true, "chord": chord, "binding": row}),
        None => json!({"resolved": false, "chord": chord, "binding": Value::Null}),
    }
}

fn handle_for_key(state: &AppWorkspaceState, params: &Value) -> Value {
    let key = str_arg(params, &["physical_or_logical_key", "key"])
        .unwrap_or("")
        .to_ascii_lowercase();
    let matches: Vec<Value> = effective_bindings(state)
        .into_iter()
        .filter(|row| {
            row.get("chord")
                .and_then(Value::as_str)
                .is_some_and(|c| !key.is_empty() && c.to_ascii_lowercase().ends_with(&key))
        })
        .collect();
    json!({"key": key, "count": matches.len(), "bindings": matches})
}

fn handle_conflicts(state: &AppWorkspaceState, params: &Value) -> Value {
    let conflicts = detect_conflicts(state);
    json!({
        "profile_id": non_empty_string(params, "profile_id", "numera_default"),
        "conflict_count": conflicts.len(),
        "conflicts": conflicts
    })
}

fn handle_audit(state: &AppWorkspaceState, params: &Value) -> Value {
    let conflicts = detect_conflicts(state);
    json!({
        "profile_id": non_empty_string(params, "profile_id", "numera_default"),
        "baseline_count": DEFAULTS.len(),
        "override_count": state.shortcut_overrides.len(),
        "conflict_count": conflicts.len(),
        "conflicts": conflicts
    })
}

fn handle_undo(state: &mut AppWorkspaceState) -> Value {
    let Some(prev) = state.shortcut_undo.pop() else {
        return json!({"undone": false, "revision": state.revision});
    };
    let current = std::mem::replace(&mut state.shortcut_overrides, prev);
    state.shortcut_redo.push(current);
    let rev = state.bump();
    json!({"undone": true, "revision": rev, "override_count": state.shortcut_overrides.len()})
}

fn handle_redo(state: &mut AppWorkspaceState) -> Value {
    let Some(next) = state.shortcut_redo.pop() else {
        return json!({"redone": false, "revision": state.revision});
    };
    let current = std::mem::replace(&mut state.shortcut_overrides, next);
    state.shortcut_undo.push(current);
    let rev = state.bump();
    json!({"redone": true, "revision": rev, "override_count": state.shortcut_overrides.len()})
}

fn handle_presets_list(state: &AppWorkspaceState) -> Value {
    let items: Vec<&Value> = state.shortcut_profiles.values().collect();
    json!({"count": items.len(), "presets": items})
}

fn handle_presets_save(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let name = non_empty_string(params, "name", "Custom Shortcuts");
    let pid = params
        .get("preset_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| slug_id("keymap", &name, state.revision));
    let entry = json!({
        "id": pid,
        "name": name,
        "builtin": false,
        "overrides": state.shortcut_overrides
    });
    state.shortcut_profiles.insert(pid.clone(), entry.clone());
    let rev = state.bump();
    json!({"revision": rev, "preset": entry})
}

fn handle_presets_apply(state: &mut AppWorkspaceState, params: &Value) -> Result<Value> {
    let pid = str_arg(params, &["preset_id", "id"]).unwrap_or("numera_default");
    let profile = state
        .shortcut_profiles
        .get(pid)
        .ok_or_else(DomainError::object_not_found)?;
    let next: BTreeMap<String, String> = profile
        .get("overrides")
        .and_then(Value::as_object)
        .map(|obj| {
            obj.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_owned())))
                .collect()
        })
        .unwrap_or_default();
    state.shortcut_undo.push(state.shortcut_overrides.clone());
    state.shortcut_redo.clear();
    state.shortcut_overrides = next;
    let rev = state.bump();
    Ok(json!({"revision": rev, "applied_preset_id": pid, "conflicts": detect_conflicts(state)}))
}

fn handle_presets_import(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let name = non_empty_string(params, "name", "Imported Keymap");
    let pid = params
        .get("preset_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| slug_id("keymap", &name, state.revision));
    let overrides = params
        .get("overrides")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let entry = json!({"id": pid, "name": name, "builtin": false, "overrides": overrides});
    state.shortcut_profiles.insert(pid.clone(), entry.clone());
    if bool_arg(params, &["activate"], false)
        && let Some(obj) = entry.get("overrides").and_then(Value::as_object)
    {
        state.shortcut_undo.push(state.shortcut_overrides.clone());
        state.shortcut_overrides = obj
            .iter()
            .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_owned())))
            .collect();
    }
    let rev = state.bump();
    json!({"revision": rev, "preset": entry, "unknown_commands": []})
}

fn handle_presets_export(state: &AppWorkspaceState, params: &Value) -> Result<Value> {
    let pid = opt_str(params, "preset_id")
        .or_else(|| opt_str(params, "profile_id"))
        .unwrap_or("numera_default");
    let entry = state
        .shortcut_profiles
        .get(pid)
        .ok_or_else(DomainError::object_not_found)?;
    Ok(json!({"schema_version": 1, "format": "numera_shortcuts", "preset": entry}))
}

fn handle_presets_remove(state: &mut AppWorkspaceState, params: &Value) -> Result<Value> {
    let pid = str_arg(params, &["preset_id", "id"]).unwrap_or("");
    if state
        .shortcut_profiles
        .get(pid)
        .and_then(|v| v.get("builtin"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return Err(DomainError::new(
            "VALIDATION_ERROR",
            "Built-in shortcut presets cannot be removed",
        ));
    }
    let removed = !pid.is_empty() && state.shortcut_profiles.remove(pid).is_some();
    let rev = state.bump();
    Ok(json!({"revision": rev, "preset_id": pid, "removed": removed}))
}
