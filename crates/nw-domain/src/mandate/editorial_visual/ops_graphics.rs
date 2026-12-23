//! Handlers for `graphics.*` mandate operations (25 operations).

use super::{
    EditorialVisualState, GraphicLayer, GraphicTemplate, TextSpanStyle, bump_revision,
    check_revision, next_id, ok_revision, opt_bool, opt_f64, opt_str, req_str, str_list,
};
use crate::{DomainError, Result};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) fn handle(
    state: &mut EditorialVisualState,
    id: &str,
    params: &Value,
) -> Option<Result<Value>> {
    if !id.starts_with("graphics.") {
        return None;
    }
    Some(dispatch(state, id, params))
}

fn dispatch(state: &mut EditorialVisualState, id: &str, params: &Value) -> Result<Value> {
    match id {
        "graphics.constraints.update" => {
            check_revision(state, params)?;
            let lid = req_str(params, "layer_id")?;
            let layer = state
                .graphic_layers
                .get_mut(&lid)
                .ok_or_else(DomainError::object_not_found)?;
            let ref_id = opt_str(params, "reference_layer_or_frame").unwrap_or("frame");
            if ref_id == lid {
                return Err(DomainError::new(
                    "VALIDATION_ERROR",
                    "Constraint cannot reference itself",
                ));
            }
            let entry = json!({
                "reference": ref_id,
                "edges": params.get("edges").cloned().unwrap_or(json!([])),
                "offsets": params.get("offsets").cloned().unwrap_or(json!({}))
            });
            layer.constraints.insert("pin".into(), entry.clone());
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"layer_id": lid, "constraint": entry}),
            ))
        }
        "graphics.controls.inspect" => {
            let gid = req_str(params, "graphic_instance_id")?;
            let controls: BTreeMap<String, Value> = state
                .graphic_layers
                .values()
                .filter(|l| l.graphic_id == gid || l.id == gid)
                .flat_map(|l| l.controls.clone())
                .collect();
            Ok(json!({"graphic_instance_id": gid, "controls": controls}))
        }
        "graphics.controls.update" => {
            check_revision(state, params)?;
            let gid = req_str(params, "graphic_instance_id")?;
            let values = params
                .get("control_values")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let mut updated = 0usize;
            for layer in state.graphic_layers.values_mut() {
                if layer.graphic_id == gid || layer.id == gid {
                    for (k, v) in &values {
                        layer.controls.insert(k.clone(), v.clone());
                    }
                    updated += 1;
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"graphic_instance_id": gid, "updated_layers": updated}),
            ))
        }
        "graphics.from_captions" => {
            check_revision(state, params)?;
            let cues = str_list(params, "cue_ids");
            let gid = next_id(state, "gfx-cap");
            let mut created = Vec::new();
            for cue in &cues {
                let lid = next_id(state, "layer");
                let layer = GraphicLayer {
                    id: lid.clone(),
                    graphic_id: gid.clone(),
                    kind: "text".into(),
                    orientation: "horizontal".into(),
                    layout_type: "paragraph".into(),
                    text: format!("Caption {cue}"),
                    font_family: "Vazirmatn".into(),
                    font_size: 42.0,
                    color: "#FFFFFF".into(),
                    x: 160.0,
                    y: 860.0,
                    width: 1600.0,
                    height: 140.0,
                    z_index: state.graphic_layers.len() as i32,
                    wrap_policy: "word".into(),
                    spans: Vec::new(),
                    constraints: BTreeMap::new(),
                    controls: BTreeMap::new(),
                    roll_config: None,
                    time_regions: None,
                };
                state.graphic_layers.insert(lid.clone(), layer);
                created.push(lid);
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({
                    "graphic_id": gid,
                    "created_layers": created,
                    "retain_captions": opt_bool(params, "retain_captions", true)
                }),
            ))
        }
        "graphics.inspect" => {
            let gid = opt_str(params, "graphic_id").unwrap_or("");
            let layers: Vec<_> = state
                .graphic_layers
                .values()
                .filter(|l| gid.is_empty() || l.graphic_id == gid)
                .collect();
            Ok(json!({"graphic_id": gid, "layers": layers}))
        }
        "graphics.layers.add" => {
            check_revision(state, params)?;
            let lid = next_id(state, "layer");
            let gid = opt_str(params, "graphic_id_or_placement")
                .unwrap_or("gfx-1")
                .to_owned();
            let bounds = params.get("bounds").and_then(Value::as_object);
            let num = |k: &str, def: f64| {
                bounds
                    .and_then(|b| b.get(k))
                    .and_then(Value::as_f64)
                    .filter(|v| v.is_finite())
                    .unwrap_or_else(|| opt_f64(params, k, def))
            };
            let layer = GraphicLayer {
                id: lid.clone(),
                graphic_id: gid,
                kind: opt_str(params, "kind").unwrap_or("text").to_owned(),
                orientation: opt_str(params, "orientation")
                    .unwrap_or("horizontal")
                    .to_owned(),
                layout_type: "point".into(),
                text: opt_str(params, "text").unwrap_or("").to_owned(),
                font_family: opt_str(params, "font_family")
                    .unwrap_or("Vazirmatn")
                    .to_owned(),
                font_size: opt_f64(params, "font_size", 48.0).clamp(6.0, 512.0),
                color: opt_str(params, "color").unwrap_or("#FFFFFF").to_owned(),
                x: num("x", 0.0),
                y: num("y", 0.0),
                width: num("width", 400.0).max(1.0),
                height: num("height", 100.0).max(1.0),
                z_index: state.graphic_layers.len() as i32,
                wrap_policy: "none".into(),
                spans: Vec::new(),
                constraints: BTreeMap::new(),
                controls: BTreeMap::new(),
                roll_config: None,
                time_regions: None,
            };
            state.graphic_layers.insert(lid, layer.clone());
            bump_revision(state);
            Ok(ok_revision(state, json!({"layer": layer})))
        }
        "graphics.layers.align" => {
            check_revision(state, params)?;
            let ids = str_list(params, "layer_ids");
            let alignment = opt_str(params, "alignment").unwrap_or("left");
            let frame_w = opt_f64(params, "frame_width", 1920.0).max(1.0);
            let frame_h = opt_f64(params, "frame_height", 1080.0).max(1.0);
            let reference = opt_str(params, "reference").unwrap_or("frame");
            let (ref_x, ref_y, ref_w, ref_h) = if reference == "selection" && !ids.is_empty() {
                let mut min_x = f64::INFINITY;
                let mut min_y = f64::INFINITY;
                let mut max_x = f64::NEG_INFINITY;
                let mut max_y = f64::NEG_INFINITY;
                for lid in &ids {
                    if let Some(l) = state.graphic_layers.get(lid) {
                        min_x = min_x.min(l.x);
                        min_y = min_y.min(l.y);
                        max_x = max_x.max(l.x + l.width);
                        max_y = max_y.max(l.y + l.height);
                    }
                }
                if min_x.is_finite() {
                    (
                        min_x,
                        min_y,
                        (max_x - min_x).max(1.0),
                        (max_y - min_y).max(1.0),
                    )
                } else {
                    (0.0, 0.0, frame_w, frame_h)
                }
            } else {
                (0.0, 0.0, frame_w, frame_h)
            };
            for lid in &ids {
                if let Some(l) = state.graphic_layers.get_mut(lid) {
                    match alignment {
                        "left" => l.x = ref_x,
                        "right" => l.x = ref_x + ref_w - l.width,
                        "center_x" | "hcenter" => l.x = ref_x + (ref_w - l.width) / 2.0,
                        "top" => l.y = ref_y,
                        "bottom" => l.y = ref_y + ref_h - l.height,
                        "center_y" | "vcenter" => l.y = ref_y + (ref_h - l.height) / 2.0,
                        _ => {}
                    }
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"aligned": ids, "alignment": alignment, "reference": reference}),
            ))
        }
        "graphics.layers.distribute" => {
            check_revision(state, params)?;
            let ids = str_list(params, "layer_ids");
            let axis = opt_str(params, "axis").unwrap_or("x");
            let mode = opt_str(params, "mode").unwrap_or("centers");
            if ids.len() >= 3 {
                let mut entries: Vec<(String, f64, f64)> = ids
                    .iter()
                    .filter_map(|lid| {
                        state.graphic_layers.get(lid).map(|l| {
                            if axis == "y" {
                                (lid.clone(), l.y, l.height)
                            } else {
                                (lid.clone(), l.x, l.width)
                            }
                        })
                    })
                    .collect();
                entries.sort_by(|a, b| a.1.total_cmp(&b.1));
                if entries.len() >= 3 {
                    let first_start = entries[0].1;
                    let last = &entries[entries.len() - 1];
                    let first_center = first_start + entries[0].2 / 2.0;
                    let last_center = last.1 + last.2 / 2.0;
                    let count = (entries.len() - 1) as f64;
                    if mode == "spaces" {
                        let total_span = (last.1 + last.2) - first_start;
                        let used: f64 = entries.iter().map(|e| e.2).sum();
                        let gap = (total_span - used) / count;
                        let mut cursor = first_start;
                        for (lid, _, size) in &entries {
                            if let Some(l) = state.graphic_layers.get_mut(lid) {
                                if axis == "y" {
                                    l.y = cursor;
                                } else {
                                    l.x = cursor;
                                }
                            }
                            cursor += size + gap;
                        }
                    } else {
                        let step = (last_center - first_center) / count;
                        for (i, (lid, _, size)) in entries.iter().enumerate() {
                            let target = first_center + step * i as f64 - size / 2.0;
                            if let Some(l) = state.graphic_layers.get_mut(lid) {
                                if axis == "y" {
                                    l.y = target;
                                } else {
                                    l.x = target;
                                }
                            }
                        }
                    }
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"distributed": ids, "axis": axis, "mode": mode}),
            ))
        }
        "graphics.layers.remove" => {
            check_revision(state, params)?;
            let ids = str_list(params, "layer_ids");
            let mut removed = Vec::new();
            for lid in ids {
                if state.graphic_layers.remove(&lid).is_some() {
                    removed.push(lid);
                }
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"removed": removed})))
        }
        "graphics.layers.reorder" => {
            check_revision(state, params)?;
            let ids = str_list(params, "layer_ids");
            let rel = opt_str(params, "relative_position").unwrap_or("front");
            let max_z = state
                .graphic_layers
                .values()
                .map(|l| l.z_index)
                .max()
                .unwrap_or(0);
            let min_z = state
                .graphic_layers
                .values()
                .map(|l| l.z_index)
                .min()
                .unwrap_or(0);
            for (i, lid) in ids.iter().enumerate() {
                if let Some(l) = state.graphic_layers.get_mut(lid) {
                    l.z_index = match rel {
                        "back" => min_z - 1 - i as i32,
                        "forward" => l.z_index + 1,
                        "backward" => l.z_index - 1,
                        _ => max_z + 1 + i as i32,
                    };
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"reordered": ids, "relative_position": rel}),
            ))
        }
        "graphics.layers.reset" => {
            check_revision(state, params)?;
            let ids = str_list(params, "layer_ids");
            for lid in &ids {
                if let Some(l) = state.graphic_layers.get_mut(lid) {
                    l.x = 0.0;
                    l.y = 0.0;
                    l.font_size = 48.0;
                    l.color = "#FFFFFF".into();
                    l.constraints.clear();
                }
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"reset": ids})))
        }
        "graphics.layers.update" => {
            check_revision(state, params)?;
            let ids = str_list(params, "layer_ids");
            let patch = params
                .get("typed_property_patch")
                .and_then(Value::as_object);
            for lid in &ids {
                if let Some(l) = state.graphic_layers.get_mut(lid)
                    && let Some(p) = patch
                {
                    if let Some(x) = p.get("x").and_then(Value::as_f64).filter(|v| v.is_finite()) {
                        l.x = x;
                    }
                    if let Some(y) = p.get("y").and_then(Value::as_f64).filter(|v| v.is_finite()) {
                        l.y = y;
                    }
                    if let Some(w) = p
                        .get("width")
                        .and_then(Value::as_f64)
                        .filter(|v| v.is_finite() && *v > 0.0)
                    {
                        l.width = w;
                    }
                    if let Some(h) = p
                        .get("height")
                        .and_then(Value::as_f64)
                        .filter(|v| v.is_finite() && *v > 0.0)
                    {
                        l.height = h;
                    }
                    if let Some(c) = p.get("color").and_then(Value::as_str) {
                        l.color = c.to_owned();
                    }
                    if let Some(ff) = p.get("font_family").and_then(Value::as_str) {
                        l.font_family = ff.to_owned();
                    }
                }
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"updated": ids})))
        }
        "graphics.objects.translate" => {
            check_revision(state, params)?;
            let delta = params
                .get("delta_sequence_pixels")
                .and_then(Value::as_array);
            let dx = delta
                .and_then(|d| d.first())
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let dy = delta
                .and_then(|d| d.get(1))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let ids = str_list(params, "explicit_graphic_layer_or_clip_ids");
            for tid in &ids {
                if let Some(l) = state.graphic_layers.get_mut(tid) {
                    l.x += dx;
                    l.y += dy;
                } else if let Some(c) = state.clips.get_mut(tid) {
                    c.position_x += dx;
                    c.position_y += dy;
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"translated": ids, "dx": dx, "dy": dy}),
            ))
        }
        "graphics.roll.update" => {
            check_revision(state, params)?;
            let gid = req_str(params, "graphic_id")?;
            let roll = json!({
                "enabled": opt_bool(params, "enabled", true),
                "direction": opt_str(params, "direction").unwrap_or("up"),
                "duration": opt_f64(params, "duration", 5.0).max(0.1)
            });
            for l in state.graphic_layers.values_mut() {
                if l.graphic_id == gid || l.id == gid {
                    l.roll_config = Some(roll.clone());
                }
            }
            bump_revision(state);
            Ok(ok_revision(state, json!({"graphic_id": gid, "roll": roll})))
        }
        "graphics.templates.export" => {
            check_revision(state, params)?;
            let gid = req_str(params, "graphic_id")?;
            let tid = next_id(state, "tmpl");
            let layers: Vec<GraphicLayer> = state
                .graphic_layers
                .values()
                .filter(|l| l.graphic_id == gid)
                .cloned()
                .collect();
            let required_fonts: Vec<String> =
                layers.iter().map(|l| l.font_family.clone()).collect();
            let tmpl = GraphicTemplate {
                id: tid.clone(),
                name: opt_str(params, "name").unwrap_or(&gid).to_owned(),
                source_graphic_id: Some(gid),
                exposed_controls: str_list(params, "exposed_controls"),
                required_fonts,
                default_duration: opt_f64(params, "default_duration", 5.0).max(0.1),
                layers,
            };
            state.graphic_templates.insert(tid, tmpl.clone());
            bump_revision(state);
            Ok(ok_revision(state, json!({"template": tmpl})))
        }
        "graphics.templates.import" => {
            check_revision(state, params)?;
            let tid = next_id(state, "tmpl");
            let tmpl = GraphicTemplate {
                id: tid.clone(),
                name: opt_str(params, "name")
                    .unwrap_or("Imported Template")
                    .to_owned(),
                source_graphic_id: opt_str(params, "input_asset_id").map(str::to_owned),
                exposed_controls: Vec::new(),
                required_fonts: vec!["Vazirmatn".into()],
                default_duration: 5.0,
                layers: Vec::new(),
            };
            state.graphic_templates.insert(tid, tmpl.clone());
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"template": tmpl, "code_executed": false}),
            ))
        }
        "graphics.templates.apply" => {
            check_revision(state, params)?;
            let tid = req_str(params, "template_id")?;
            let tmpl = state
                .graphic_templates
                .get(&tid)
                .ok_or_else(DomainError::object_not_found)?
                .clone();
            let gid = next_id(state, "gfx-inst");
            let mut created = Vec::new();
            for mut layer in tmpl.layers {
                let lid = next_id(state, "layer");
                layer.id = lid.clone();
                layer.graphic_id = gid.clone();
                state.graphic_layers.insert(lid.clone(), layer);
                created.push(lid);
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"graphic_id": gid, "layers": created, "template_id": tid}),
            ))
        }
        "graphics.templates.list" => {
            let q = opt_str(params, "query").unwrap_or("").to_lowercase();
            let items: Vec<_> = state
                .graphic_templates
                .values()
                .filter(|t| q.is_empty() || t.name.to_lowercase().contains(&q))
                .collect();
            Ok(json!({"templates": items}))
        }
        "graphics.templates.preview_plan" => Ok(json!({
            "template_id": req_str(params, "template_id")?,
            "time": opt_f64(params, "time", 0.0),
            "ffmpeg_filter": "drawtext=text='Template Preview':x=40:y=40:fontsize=36:fontcolor=0xFFFFFF:box=0",
            "planned": true
        })),
        "graphics.templates.remove" => {
            check_revision(state, params)?;
            let tid = req_str(params, "template_id")?;
            state
                .graphic_templates
                .remove(&tid)
                .ok_or_else(DomainError::object_not_found)?;
            bump_revision(state);
            Ok(ok_revision(state, json!({"removed_template_id": tid})))
        }
        "graphics.text.update" => {
            check_revision(state, params)?;
            let lid = req_str(params, "layer_id")?;
            let text = params
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let layer = state
                .graphic_layers
                .get_mut(&lid)
                .ok_or_else(DomainError::object_not_found)?;
            let char_len = text.chars().count();
            layer.text = text;
            layer.spans.retain_mut(|s| {
                if s.start >= char_len {
                    return false;
                }
                s.end = s.end.min(char_len);
                s.start < s.end
            });
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"layer_id": lid, "char_count": char_len}),
            ))
        }
        "graphics.text_layout.update" => {
            check_revision(state, params)?;
            let lid = req_str(params, "layer_id")?;
            let layer = state
                .graphic_layers
                .get_mut(&lid)
                .ok_or_else(DomainError::object_not_found)?;
            layer.layout_type = opt_str(params, "type").unwrap_or("paragraph").to_owned();
            layer.wrap_policy = opt_str(params, "wrap_policy").unwrap_or("word").to_owned();
            let layout_type = layer.layout_type.clone();
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"layer_id": lid, "layout_type": layout_type}),
            ))
        }
        "graphics.text_style.adjust" => {
            check_revision(state, params)?;
            let delta = opt_f64(params, "delta_units", 1.0);
            let ids = str_list(params, "text_layer_ids");
            for lid in &ids {
                if let Some(l) = state.graphic_layers.get_mut(lid) {
                    l.font_size = (l.font_size + delta).clamp(6.0, 512.0);
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"adjusted": ids, "delta_units": delta}),
            ))
        }
        "graphics.text_style.update" => {
            check_revision(state, params)?;
            let lid = req_str(params, "text_layer_id")?;
            let layer = state
                .graphic_layers
                .get_mut(&lid)
                .ok_or_else(DomainError::object_not_found)?;
            let range = params.get("scalar_range").and_then(Value::as_array);
            let start = range
                .and_then(|r| r.first())
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
            let end = range
                .and_then(|r| r.get(1))
                .and_then(Value::as_u64)
                .unwrap_or(layer.text.chars().count() as u64) as usize;
            let max_len = layer.text.chars().count().max(end);
            let patch = params.get("style_patch").and_then(Value::as_object);
            let span = TextSpanStyle {
                start: start.min(max_len),
                end: end.min(max_len),
                font_family: patch
                    .and_then(|p| p.get("font_family"))
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                font_size: patch
                    .and_then(|p| p.get("font_size"))
                    .and_then(Value::as_f64),
                color: patch
                    .and_then(|p| p.get("color"))
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                bold: patch.and_then(|p| p.get("bold")).and_then(Value::as_bool),
                italic: patch.and_then(|p| p.get("italic")).and_then(Value::as_bool),
            };
            layer.spans.push(span.clone());
            bump_revision(state);
            Ok(ok_revision(state, json!({"layer_id": lid, "span": span})))
        }
        "graphics.time_regions.update" => {
            check_revision(state, params)?;
            let gid = req_str(params, "graphic_id")?;
            let region = json!({
                "protected_intro": opt_f64(params, "protected_intro", 0.0).max(0.0),
                "protected_outro": opt_f64(params, "protected_outro", 0.0).max(0.0),
                "stretch_policy": opt_str(params, "stretch_policy").unwrap_or("stretch_middle")
            });
            for l in state.graphic_layers.values_mut() {
                if l.graphic_id == gid || l.id == gid {
                    l.time_regions = Some(region.clone());
                }
            }
            bump_revision(state);
            Ok(ok_revision(
                state,
                json!({"graphic_id": gid, "time_regions": region}),
            ))
        }
        _ => Err(DomainError::new(
            "UNKNOWN_COMMAND",
            format!("Unhandled graphic op: {id}"),
        )),
    }
}
