//! Handlers for UI asset views/arrangements/columns/presets, media browser, selection, tabs, timeline, transcripts & trim.

use serde_json::{Value, json};

use crate::{DomainError, Result};

use super::{
    AppWorkspaceState, bool_arg, ensure_session_obj, f64_arg, i64_arg, merge_obj, non_empty_string,
    opt_str, session_field_mut, slug_id, str_arg, str_vec, u64_arg,
};

pub(crate) fn handle(
    state: &mut AppWorkspaceState,
    id: &str,
    params: &Value,
) -> Option<Result<Value>> {
    let res = match id {
        // Asset arrangements (11)
        "ui.asset_arrangements.get" => Ok(handle_arr_get(state, params)),
        "ui.asset_arrangements.list" => Ok(handle_arr_list(state, params)),
        "ui.asset_arrangements.save" => Ok(handle_arr_save(state, params)),
        "ui.asset_arrangements.apply" => handle_arr_apply(state, params),
        "ui.asset_arrangements.remove" => Ok(handle_arr_remove(state, params)),
        "ui.asset_arrangements.update" => Ok(handle_arr_patch(state, id, params)),
        "ui.asset_arrangements.align" => Ok(handle_arr_patch(state, id, params)),
        "ui.asset_arrangements.options" => Ok(handle_arr_patch(state, id, params)),
        "ui.asset_arrangements.reset" => Ok(handle_arr_reset(state, params)),
        "ui.asset_arrangements.stack" => Ok(handle_arr_stack(state, params)),
        "ui.asset_arrangements.unstack" => Ok(handle_arr_unstack(state, params)),
        // Asset columns, views & view presets (9)
        "ui.asset_columns.list" => Ok(json!({"columns": state.asset_columns})),
        "ui.asset_columns.update" => Ok(handle_columns_update(state, params)),
        "ui.asset_views.get" => Ok(handle_view_get(state, params)),
        "ui.asset_views.update" => Ok(handle_view_update(state, params)),
        "ui.asset_view_presets.list" => Ok(handle_vp_list(state, params)),
        "ui.asset_view_presets.save" => Ok(handle_vp_save(state, params)),
        "ui.asset_view_presets.apply" => handle_vp_apply(state, params),
        "ui.asset_view_presets.rename" => handle_vp_rename(state, params),
        "ui.asset_view_presets.remove" => Ok(handle_vp_remove(state, params)),
        "ui.assets.reveal" => Ok(handle_assets_reveal(state, params)),
        // Media browser (4)
        "ui.media_browser.favorites.update" => Ok(handle_mb_favorites(state, params)),
        "ui.media_browser.recents.clear" => Ok(handle_mb_recents_clear(state)),
        "ui.media_browser.settings" => Ok(handle_mb_settings(state, params)),
        "ui.media_browser.update" => Ok(handle_mb_update(state, params)),
        // Focus, captions, markers, graphics, multicam, search (7)
        "ui.captions.visibility" => Ok(handle_session_kv(
            state,
            "captions_visibility",
            str_arg(params, &["mode"]).unwrap_or("all"),
        )),
        "ui.markers.filter" => Ok(handle_session_kv(
            state,
            "marker_filter",
            str_arg(params, &["colors"]).unwrap_or("all"),
        )),
        "ui.focus.set" => Ok(handle_session_kv(
            state,
            "focused_panel",
            str_arg(params, &["panel_id"]).unwrap_or("program"),
        )),
        "ui.focus.navigate" => Ok(handle_focus_navigate(state, params)),
        "ui.graphics.text_edit.begin" => Ok(handle_graphics_text_edit(state, params)),
        "ui.multicam.page_step" => Ok(handle_multicam(state, id, params)),
        "ui.multicam.update" => Ok(handle_multicam(state, id, params)),
        "ui.search.next" => Ok(handle_search_next(state, params)),
        // Navigation (4)
        "ui.navigation.caption" => Ok(handle_nav(state, id, params)),
        "ui.navigation.nested" => Ok(handle_nav(state, id, params)),
        "ui.navigation.seek" => Ok(handle_nav(state, id, params)),
        "ui.navigation.step" => Ok(handle_nav(state, id, params)),
        // Selection (4)
        "ui.selection.at_time" => Ok(handle_selection(state, id, params)),
        "ui.selection.match" => Ok(handle_selection(state, id, params)),
        "ui.selection.navigate" => Ok(handle_selection(state, id, params)),
        "ui.selection.set" => Ok(handle_selection(state, id, params)),
        // Tabs, source, timeline (8)
        "ui.sequence_tabs.update" => Ok(handle_tabs(state, "sequence_tabs", "sequence_id", params)),
        "ui.source_tabs.update" => Ok(handle_tabs(state, "source_tabs", "asset_id", params)),
        "ui.source.inspect" => Ok(
            json!({"source_tab_id": opt_str(params, "source_tab_id"), "tabs": state.ui_session.get("source_tabs").cloned().unwrap_or(json!([]))}),
        ),
        "ui.timeline.settings" => Ok(handle_timeline_settings(state, params)),
        "ui.timeline.targeting.shift" => Ok(handle_timeline_targeting_shift(state, params)),
        "ui.timeline.targeting.update" => Ok(handle_timeline_targeting_update(state, params)),
        "ui.timeline.track_heights.update" => Ok(handle_track_heights(state, params)),
        "ui.timeline.viewport.update" => Ok(handle_viewport(state, params)),
        // Transcripts & trim (5)
        "ui.transcripts.navigate" => Ok(handle_transcripts(state, id, params)),
        "ui.transcripts.update" => Ok(handle_transcripts(state, id, params)),
        "ui.trim.inspect" => {
            Ok(json!({"trim": state.ui_session.get("trim").cloned().unwrap_or(json!({}))}))
        }
        "ui.trim.playback.update" => Ok(handle_trim_playback(state, params)),
        "ui.trim.selection.update" => Ok(handle_trim_selection(state, params)),
        _ => return None,
    };
    Some(res)
}

fn handle_arr_get(state: &AppWorkspaceState, params: &Value) -> Value {
    let vid = non_empty_string(params, "view_id", "default");
    let current = state
        .ui_session
        .get("arrangements")
        .and_then(|v| v.get(&vid))
        .cloned()
        .unwrap_or_else(|| json!({"view_id": vid, "positions": {}, "stacks": {}, "options": {}}));
    json!({"view_id": vid, "arrangement": current})
}

fn handle_arr_list(state: &AppWorkspaceState, params: &Value) -> Value {
    let q = str_arg(params, &["query"])
        .unwrap_or("")
        .to_ascii_lowercase();
    let items: Vec<&Value> = state
        .asset_arrangements
        .values()
        .filter(|v| {
            q.is_empty()
                || v.get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|n| n.to_ascii_lowercase().contains(&q))
        })
        .collect();
    json!({"count": items.len(), "arrangements": items})
}

fn handle_arr_save(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let name = non_empty_string(params, "name", "Arrangement");
    let vid = non_empty_string(params, "view_id", "default");
    let aid = params
        .get("arrangement_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| slug_id("arr", &name, state.revision));
    let data = state
        .ui_session
        .get("arrangements")
        .and_then(|v| v.get(&vid))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let entry = json!({"id": aid, "name": name, "view_id": vid, "data": data});
    state.asset_arrangements.insert(aid.clone(), entry.clone());
    let rev = state.bump();
    json!({"revision": rev, "arrangement": entry})
}

fn handle_arr_apply(state: &mut AppWorkspaceState, params: &Value) -> Result<Value> {
    let aid = str_arg(params, &["arrangement_id", "id"]).unwrap_or("");
    let vid = non_empty_string(params, "view_id", "default");
    let entry = state
        .asset_arrangements
        .get(aid)
        .cloned()
        .ok_or_else(DomainError::object_not_found)?;
    if let Some(obj) = session_field_mut(&mut state.ui_session, "arrangements").as_object_mut() {
        obj.insert(vid.clone(), entry.get("data").cloned().unwrap_or(json!({})));
    }
    let rev = state.bump();
    Ok(json!({"revision": rev, "view_id": vid, "arrangement_id": aid}))
}

fn handle_arr_remove(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let aid = str_arg(params, &["arrangement_id", "id"]).unwrap_or("");
    let removed = !aid.is_empty() && state.asset_arrangements.remove(aid).is_some();
    let rev = state.bump();
    json!({"revision": rev, "arrangement_id": aid, "removed": removed})
}

fn handle_arr_patch(state: &mut AppWorkspaceState, id: &str, params: &Value) -> Value {
    let vid = non_empty_string(params, "view_id", "default");
    let entry = session_field_mut(&mut state.ui_session, "arrangements")
        .as_object_mut()
        .map(|obj| {
            obj.entry(vid.clone())
                .or_insert_with(|| json!({"positions": {}, "stacks": {}, "options": {}}))
        })
        .cloned()
        .unwrap_or_else(|| json!({}));
    let mut updated = entry;
    if let Some(map) = params.as_object() {
        merge_obj(&mut updated, map);
    }
    updated["last_action"] = json!(id);
    if let Some(obj) = session_field_mut(&mut state.ui_session, "arrangements").as_object_mut() {
        obj.insert(vid.clone(), updated.clone());
    }
    let rev = state.bump();
    json!({"revision": rev, "view_id": vid, "arrangement": updated})
}

fn handle_arr_reset(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let vid = non_empty_string(params, "view_id", "default");
    let reset = json!({"positions": {}, "stacks": {}, "options": {}, "grid": "default"});
    if let Some(obj) = session_field_mut(&mut state.ui_session, "arrangements").as_object_mut() {
        obj.insert(vid.clone(), reset.clone());
    }
    let rev = state.bump();
    json!({"revision": rev, "view_id": vid, "arrangement": reset})
}

fn handle_arr_stack(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let vid = non_empty_string(params, "view_id", "default");
    let sid = non_empty_string(params, "stack_id", &format!("stack_{}", state.revision));
    let items = str_vec(params, "item_ids");
    if let Some(arrs) = session_field_mut(&mut state.ui_session, "arrangements").as_object_mut() {
        let view = arrs
            .entry(vid.clone())
            .or_insert_with(|| json!({"stacks": {}}));
        if let Some(stacks) = view
            .as_object_mut()
            .map(|m| m.entry("stacks").or_insert_with(|| json!({})))
            .and_then(Value::as_object_mut)
        {
            stacks.insert(sid.clone(), json!(items));
        }
    }
    let rev = state.bump();
    json!({"revision": rev, "view_id": vid, "stack_id": sid, "item_ids": items})
}

fn handle_arr_unstack(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let vid = non_empty_string(params, "view_id", "default");
    let sid = str_arg(params, &["stack_id"]).unwrap_or("");
    let mut removed = false;
    if let Some(arrs) = session_field_mut(&mut state.ui_session, "arrangements").as_object_mut()
        && let Some(stacks) = arrs
            .get_mut(&vid)
            .and_then(|v| v.get_mut("stacks"))
            .and_then(Value::as_object_mut)
    {
        removed = stacks.remove(sid).is_some();
    }
    let rev = state.bump();
    json!({"revision": rev, "view_id": vid, "stack_id": sid, "unstacked": removed})
}

fn handle_columns_update(state: &mut AppWorkspaceState, params: &Value) -> Value {
    if let Some(cols) = params.get("columns") {
        state.asset_columns = cols.clone();
    }
    let rev = state.bump();
    json!({"revision": rev, "columns": state.asset_columns})
}

fn handle_view_get(state: &AppWorkspaceState, params: &Value) -> Value {
    let vid = non_empty_string(params, "view_id", "default");
    let view = state
        .ui_session
        .get("asset_views")
        .and_then(|v| v.get(&vid))
        .cloned()
        .unwrap_or_else(|| json!({"view_id": vid, "mode": "list", "thumbnail_size": "medium"}));
    json!({"view_id": vid, "view": view})
}

fn handle_view_update(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let vid = non_empty_string(params, "view_id", "default");
    let mut view = handle_view_get(state, params)["view"].clone();
    if let Some(map) = params.as_object() {
        merge_obj(&mut view, map);
    }
    if let Some(obj) = session_field_mut(&mut state.ui_session, "asset_views").as_object_mut() {
        obj.insert(vid.clone(), view.clone());
    }
    let rev = state.bump();
    json!({"revision": rev, "view_id": vid, "view": view})
}

fn handle_vp_list(state: &AppWorkspaceState, params: &Value) -> Value {
    let q = str_arg(params, &["query"])
        .unwrap_or("")
        .to_ascii_lowercase();
    let items: Vec<&Value> = state
        .asset_view_presets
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

fn handle_vp_save(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let name = non_empty_string(params, "name", "View Preset");
    let vid = non_empty_string(params, "view_id", "default");
    let pid = params
        .get("preset_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| slug_id("viewp", &name, state.revision));
    let view = handle_view_get(state, params)["view"].clone();
    let entry = json!({"id": pid, "name": name, "view_id": vid, "view": view});
    state.asset_view_presets.insert(pid.clone(), entry.clone());
    let rev = state.bump();
    json!({"revision": rev, "preset": entry})
}

fn handle_vp_apply(state: &mut AppWorkspaceState, params: &Value) -> Result<Value> {
    let pid = str_arg(params, &["preset_id", "id"]).unwrap_or("");
    let vid = non_empty_string(params, "view_id", "default");
    let entry = state
        .asset_view_presets
        .get(pid)
        .cloned()
        .ok_or_else(DomainError::object_not_found)?;
    if let Some(obj) = session_field_mut(&mut state.ui_session, "asset_views").as_object_mut() {
        obj.insert(vid.clone(), entry.get("view").cloned().unwrap_or(json!({})));
    }
    let rev = state.bump();
    Ok(json!({"revision": rev, "view_id": vid, "preset_id": pid}))
}

fn handle_vp_rename(state: &mut AppWorkspaceState, params: &Value) -> Result<Value> {
    let pid = str_arg(params, &["preset_id", "id"]).unwrap_or("");
    if pid.is_empty() {
        return Ok(json!({"renamed": false}));
    }
    let entry = state
        .asset_view_presets
        .get_mut(pid)
        .ok_or_else(DomainError::object_not_found)?;
    entry["name"] = json!(non_empty_string(params, "name", "View Preset"));
    let updated = entry.clone();
    let rev = state.bump();
    Ok(json!({"revision": rev, "preset": updated}))
}

fn handle_vp_remove(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let pid = str_arg(params, &["preset_id", "id"]).unwrap_or("");
    let removed = !pid.is_empty() && state.asset_view_presets.remove(pid).is_some();
    let rev = state.bump();
    json!({"revision": rev, "preset_id": pid, "removed": removed})
}

fn handle_assets_reveal(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let target = opt_str(params, "asset_or_sequence_id").unwrap_or("");
    ensure_session_obj(&mut state.ui_session).insert("revealed_asset".into(), json!(target));
    let rev = state.bump();
    json!({"revision": rev, "revealed": target})
}

fn handle_mb_favorites(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let dir = non_empty_string(params, "root_or_directory_ref", "");
    let fav = bool_arg(params, &["favorite"], true);
    if !dir.is_empty()
        && let Some(arr) = state
            .media_browser_prefs
            .get_mut("favorites")
            .and_then(Value::as_array_mut)
    {
        if fav {
            if !arr.iter().any(|v| v.as_str() == Some(&dir)) {
                arr.push(json!(dir));
            }
        } else {
            arr.retain(|v| v.as_str() != Some(&dir));
        }
    }
    let rev = state.bump();
    json!({"revision": rev, "favorites": state.media_browser_prefs.get("favorites").cloned().unwrap_or(json!([]))})
}

fn handle_mb_recents_clear(state: &mut AppWorkspaceState) -> Value {
    state.media_browser_prefs["recents"] = json!([]);
    let rev = state.bump();
    json!({"revision": rev, "recents": []})
}

fn handle_mb_settings(state: &mut AppWorkspaceState, params: &Value) -> Value {
    if let Some(map) = params.as_object() {
        merge_obj(&mut state.media_browser_prefs, map);
    }
    let rev = state.bump();
    json!({"revision": rev, "settings": state.media_browser_prefs})
}

fn handle_mb_update(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let dir = non_empty_string(params, "relative_directory", "/");
    state.media_browser_prefs["directory"] = json!(dir);
    if let Some(arr) = state
        .media_browser_prefs
        .get_mut("recents")
        .and_then(Value::as_array_mut)
        && !arr.iter().any(|v| v.as_str() == Some(&dir))
    {
        arr.push(json!(dir));
    }
    let rev = state.bump();
    json!({"revision": rev, "directory": dir})
}

fn handle_session_kv(state: &mut AppWorkspaceState, key: &str, value: &str) -> Value {
    ensure_session_obj(&mut state.ui_session).insert(key.into(), json!(value));
    let rev = state.bump();
    json!({"revision": rev, key: value})
}

fn handle_focus_navigate(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let visible: Vec<String> = state
        .panels
        .iter()
        .filter(|(_, on)| **on)
        .map(|(k, _)| k.clone())
        .collect();
    if visible.is_empty() {
        return json!({"focused_panel": Value::Null});
    }
    let cur = str_arg(params, &["current_panel_id"]).unwrap_or("");
    let idx = visible.iter().position(|p| p == cur).unwrap_or(0);
    let forward = str_arg(params, &["direction"]).unwrap_or("next") != "previous";
    let next_idx = if forward {
        (idx + 1) % visible.len()
    } else {
        (idx + visible.len() - 1) % visible.len()
    };
    let next = visible[next_idx].clone();
    ensure_session_obj(&mut state.ui_session).insert("focused_panel".into(), json!(next));
    let rev = state.bump();
    json!({"revision": rev, "focused_panel": next})
}

fn handle_graphics_text_edit(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let layer = non_empty_string(params, "explicit_text_layer_id", "");
    ensure_session_obj(&mut state.ui_session).insert("text_edit_layer".into(), json!(layer));
    let rev = state.bump();
    json!({"revision": rev, "editing_layer_id": layer, "active": !layer.is_empty()})
}

fn handle_multicam(state: &mut AppWorkspaceState, id: &str, params: &Value) -> Value {
    let cells = u64_arg(params, &["cells_per_side"], 2).clamp(1, 4);
    let page = i64_arg(params, &["page_count"], 1);
    let mc = json!({"action": id, "cells_per_side": cells, "page_step": page});
    ensure_session_obj(&mut state.ui_session).insert("multicam".into(), mc.clone());
    let rev = state.bump();
    json!({"revision": rev, "multicam": mc})
}

fn handle_search_next(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let direction = non_empty_string(params, "direction", "next");
    let rev = state.bump();
    json!({"revision": rev, "search_id": opt_str(params, "search_id"), "direction": direction})
}

fn handle_nav(state: &mut AppWorkspaceState, id: &str, params: &Value) -> Value {
    let nav = json!({"action": id, "destination": opt_str(params, "destination"), "step": i64_arg(params, &["signed_frame_count"], 0)});
    ensure_session_obj(&mut state.ui_session).insert("last_navigation".into(), nav.clone());
    let rev = state.bump();
    json!({"revision": rev, "navigation": nav})
}

fn handle_selection(state: &mut AppWorkspaceState, id: &str, params: &Value) -> Value {
    let items = params
        .get("cue_ids")
        .or_else(|| params.get("seed_clip_ids"))
        .or_else(|| params.get("item_ids"))
        .cloned()
        .unwrap_or_else(|| json!([]));
    ensure_session_obj(&mut state.ui_session).insert("selection".into(), items.clone());
    let rev = state.bump();
    json!({"revision": rev, "action": id, "selection": items})
}

fn handle_tabs(state: &mut AppWorkspaceState, field: &str, id_key: &str, params: &Value) -> Value {
    let action = non_empty_string(params, "action", "open");
    let target = str_arg(params, &[id_key]).unwrap_or("").to_owned();
    let arr = session_field_mut(&mut state.ui_session, field);
    if !arr.is_array() {
        *arr = json!([]);
    }
    if let Some(list) = arr.as_array_mut() {
        match action.as_str() {
            "close_all" => list.clear(),
            "close_others" => list.retain(|v| v.as_str() == Some(&target)),
            "close" => list.retain(|v| v.as_str() != Some(&target)),
            _ if !target.is_empty() && !list.iter().any(|v| v.as_str() == Some(&target)) => {
                list.push(json!(target));
            }
            _ => {}
        }
    }
    let snapshot = arr.clone();
    let rev = state.bump();
    json!({"revision": rev, field: snapshot})
}

fn handle_timeline_settings(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let snapping = bool_arg(params, &["snapping"], true);
    ensure_session_obj(&mut state.ui_session).insert("snapping".into(), json!(snapping));
    let rev = state.bump();
    json!({"revision": rev, "snapping": snapping})
}

fn handle_timeline_targeting_shift(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let dir = non_empty_string(params, "visual_direction", "up");
    ensure_session_obj(&mut state.ui_session).insert("last_target_shift".into(), json!(dir));
    let rev = state.bump();
    json!({"revision": rev, "shifted": dir, "media_kind": non_empty_string(params, "media_kind", "video")})
}

fn handle_timeline_targeting_update(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let tgt = json!({
        "source_patches": params.get("source_patches").cloned().unwrap_or(json!([])),
        "destination_targets": params.get("destination_targets").cloned().unwrap_or(json!([]))
    });
    ensure_session_obj(&mut state.ui_session).insert("targeting".into(), tgt.clone());
    let rev = state.bump();
    json!({"revision": rev, "targeting": tgt})
}

fn handle_track_heights(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let heights = params
        .get("explicit_heights")
        .cloned()
        .unwrap_or_else(|| json!({}));
    ensure_session_obj(&mut state.ui_session).insert("track_heights".into(), heights.clone());
    let rev = state.bump();
    json!({"revision": rev, "mode": non_empty_string(params, "mode", "expand_or_restore"), "track_heights": heights})
}

fn handle_viewport(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let vp = json!({
        "scale": f64_arg(params, &["factor", "scale"], 1.0).clamp(0.05, 64.0),
        "anchor_time": u64_arg(params, &["anchor_time"], 0),
        "viewport_width": u64_arg(params, &["viewport_width"], 1280)
    });
    ensure_session_obj(&mut state.ui_session).insert("viewport".into(), vp.clone());
    let rev = state.bump();
    json!({"revision": rev, "viewport": vp})
}

fn handle_transcripts(state: &mut AppWorkspaceState, id: &str, params: &Value) -> Value {
    let tr = json!({"action": id, "direction": opt_str(params, "direction"), "unit": opt_str(params, "unit")});
    ensure_session_obj(&mut state.ui_session).insert("transcript".into(), tr.clone());
    let rev = state.bump();
    json!({"revision": rev, "transcript": tr})
}

fn handle_trim_playback(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let rate = f64_arg(params, &["rate", "playback_rate"], 0.0);
    let action = non_empty_string(params, "action", "stop");
    let trim = session_field_mut(&mut state.ui_session, "trim");
    trim["playback_rate"] = json!(rate);
    trim["active"] = json!(action != "cancel" && action != "stop");
    let snapshot = trim.clone();
    let rev = state.bump();
    json!({"revision": rev, "trim": snapshot})
}

fn handle_trim_selection(state: &mut AppWorkspaceState, params: &Value) -> Value {
    let points = params
        .get("edit_points")
        .cloned()
        .unwrap_or_else(|| json!([]));
    let trim = session_field_mut(&mut state.ui_session, "trim");
    trim["selection"] = points.clone();
    let snapshot = trim.clone();
    let rev = state.bump();
    json!({"revision": rev, "trim": snapshot})
}
