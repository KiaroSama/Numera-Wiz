//! Unit tests for the editorial visual mandate slice (157 canonical operations).

use super::{EditorialVisualState, all_specs, apply_operation, lookup_spec};
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn smoke_params(id: &str) -> Value {
    match id {
        "assets.generators.update" => json!({"asset_id": "a-gen", "color": "#ff0000"}),
        "assets.graphics.promote" => json!({"graphic_clip_id": "clip-1", "name": "Promo"}),
        "assets.labels.update" => json!({"target_ids": ["a-1"], "label_id": "violet"}),
        "assets.luts.import" => {
            json!({"name": "SmokeLUT", "format": "cube", "input_asset_id": "src-lut"})
        }
        "assets.luts.export" | "assets.luts.remove" => json!({"lut_id": "lut-missing"}),
        "assets.move_to_bin" => json!({"item_ids": ["a-1"], "destination_bin_id": "bin-1"}),
        "assets.poster.update" => json!({"asset_id": "a-1", "source_time": 1.5}),
        "assets.rename" => json!({"item_id": "a-1", "name": "Renamed"}),
        "assets.replace_source" => json!({"asset_id": "a-1", "replacement_asset_id": "a-2"}),
        "assets.source_settings.inspect" | "assets.timecode.update" | "assets.subclips.add" => {
            json!({"asset_id": "a-1", "start_timecode_or_frame": "01:00:00:00"})
        }
        "assets.subclips.update" => json!({"subclip_id": "sub-missing"}),
        "analysis.masks.track_plan" => json!({"mask_id": "mask-1"}),
        "capture.synchronize" | "capture.stop" => json!({"capture_id": "cap-missing"}),
        "clips.insert_hold" | "clips.replace_source" => {
            json!({"clip_id": "c-missing", "new_asset_id": "a-2"})
        }
        "clips.update" => json!({"clip_or_asset_id": "c-1", "name": "Clip"}),
        "color.match.plan" => json!({"clip_id": "c-1"}),
        "graphics.constraints.update" | "graphics.text.update" | "graphics.text_layout.update" => {
            json!({"layer_id": "layer-missing", "text": "Hi"})
        }
        "graphics.controls.inspect" | "graphics.controls.update" => {
            json!({"graphic_instance_id": "gfx-1"})
        }
        "graphics.roll.update" | "graphics.time_regions.update" | "graphics.templates.export" => {
            json!({"graphic_id": "gfx-1"})
        }
        "graphics.templates.apply"
        | "graphics.templates.preview_plan"
        | "graphics.templates.remove" => {
            json!({"template_id": "tmpl-missing"})
        }
        "graphics.text_style.update" => json!({"text_layer_id": "layer-missing"}),
        "masks.geometry.round" | "masks.remove" | "masks.update" => {
            json!({"mask_id": "mask-missing"})
        }
        "masks.vertices.add" => {
            json!({"mask_id": "mask-missing", "position": {"x": 0.5, "y": 0.5}})
        }
        "masks.vertices.remove" | "masks.vertices.update" => {
            json!({"mask_id": "mask-missing", "vertex_id": "v-1"})
        }
        "multicam.inspect" | "multicam.audio_policy.update" | "multicam.cameras.update" => {
            json!({"multicam_id": "mc-missing"})
        }
        "multicam.angles.cut" => json!({"clip_id": "c-1", "angle_id": "angle-1"}),
        "multicam.angles.select" => json!({"clip_ids": ["c-1"], "angle_id": "angle-1"}),
        "multicam.record.stop" => json!({"pass_id": "pass-missing"}),
        "sequences.color.update"
        | "sequences.edit_policy.update"
        | "sequences.extract_subsequence"
        | "sequences.simplify"
        | "sequences.update" => json!({"sequence_id": "seq-1"}),
        "timeline.match_frame" => json!({"clip_id": "c-missing"}),
        "timeline.reverse_match_frame" => json!({"asset_id": "a-1", "source_time": 1.0}),
        "transitions.defaults.update" => {
            json!({"media_kind": "video", "capability_id": "nw.transition.cross_dissolve"})
        }
        "transitions.update" => json!({"transition_id": "trans-missing"}),
        _ => json!({}),
    }
}

#[test]
fn specs_contain_157_unique_valid_entries() {
    let specs = all_specs();
    assert_eq!(specs.len(), 157, "expected exactly 157 specs");
    let mut seen = BTreeSet::new();
    for spec in specs {
        assert!(seen.insert(spec.id), "duplicate spec id: {}", spec.id);
        assert!(
            spec.label.chars().count() <= 64,
            "label exceeds 64 chars for {}: {}",
            spec.id,
            spec.label
        );
        assert!(lookup_spec(spec.id).is_some());
    }
}

#[test]
fn every_spec_id_dispatches_without_unknown_command() {
    let mut state = EditorialVisualState::default();
    for spec in all_specs() {
        let params = smoke_params(spec.id);
        let result = apply_operation(&mut state, spec.id, &params);
        if let Err(err) = result {
            assert_ne!(
                err.code, "UNKNOWN_COMMAND",
                "spec {} had no handler in apply_operation",
                spec.id
            );
        }
    }
}

#[test]
fn color_and_lut_crud_round_trip() {
    let mut state = EditorialVisualState::default();
    let spaces = apply_operation(&mut state, "color.spaces.list", &json!({})).expect("spaces");
    assert!(spaces["spaces"].as_array().is_some_and(|a| a.len() >= 5));

    let rev = state.revision;
    let imported = apply_operation(
        &mut state,
        "assets.luts.import",
        &json!({
            "expected_revision": rev,
            "input_asset_id": "a-lut",
            "name": "Cinematic",
            "format": "cube"
        }),
    )
    .expect("import");
    let lut_id = imported["lut"]["id"].as_str().expect("id").to_owned();

    let exported = apply_operation(
        &mut state,
        "assets.luts.export",
        &json!({"lut_id": lut_id, "format": "cube"}),
    )
    .expect("export");
    assert_eq!(exported["exported"], true);

    let rev = state.revision;
    apply_operation(
        &mut state,
        "color.chain.update",
        &json!({
            "expected_revision": rev,
            "clip_ids": ["clip-1"],
            "slot": "input",
            "lut_id_or_none": lut_id,
            "input_domain": "rec2020_pq"
        }),
    )
    .expect("chain update");
    assert_eq!(
        state.color_chains["clip-1"].input_lut_id.as_deref(),
        Some(lut_id.as_str())
    );

    let rev = state.revision;
    apply_operation(
        &mut state,
        "assets.luts.remove",
        &json!({"expected_revision": rev, "lut_id": lut_id}),
    )
    .expect("remove");
    assert!(state.color_chains["clip-1"].input_lut_id.is_none());
}

#[test]
fn graphics_align_distribute_and_text_span_clamp() {
    let mut state = EditorialVisualState::default();
    let mut ids = Vec::new();
    for x in [100.0, 200.0, 700.0] {
        let added = apply_operation(
            &mut state,
            "graphics.layers.add",
            &json!({
                "graphic_id_or_placement": "gfx-title",
                "kind": "text",
                "text": "Hello",
                "bounds": {"x": x, "y": 50.0, "width": 100.0, "height": 40.0}
            }),
        )
        .expect("add layer");
        ids.push(added["layer"]["id"].as_str().expect("id").to_owned());
    }

    apply_operation(
        &mut state,
        "graphics.layers.distribute",
        &json!({"layer_ids": ids, "axis": "x", "mode": "centers"}),
    )
    .expect("distribute");
    assert!((state.graphic_layers[&ids[1]].x - 400.0).abs() < 1e-6);

    apply_operation(
        &mut state,
        "graphics.layers.align",
        &json!({"layer_ids": ids, "reference": "frame", "alignment": "right", "frame_width": 1920.0}),
    )
    .expect("align");
    assert!((state.graphic_layers[&ids[0]].x - 1820.0).abs() < 1e-6);

    apply_operation(
        &mut state,
        "graphics.text_style.update",
        &json!({"text_layer_id": ids[0], "scalar_range": [0, 5], "style_patch": {"bold": true}}),
    )
    .expect("style span");
    apply_operation(
        &mut state,
        "graphics.text.update",
        &json!({"layer_id": ids[0], "text": "Hi"}),
    )
    .expect("text update");
    assert_eq!(state.graphic_layers[&ids[0]].spans[0].end, 2);
}

#[test]
fn mask_vertex_round_trip_and_minimum_guard() {
    let mut state = EditorialVisualState::default();
    let created = apply_operation(
        &mut state,
        "masks.add",
        &json!({"target_effect_or_clip_id": "clip-1", "shape": "polygon", "feather": 4.0}),
    )
    .expect("mask add");
    let mid = created["mask"]["id"].as_str().expect("id").to_owned();
    assert_eq!(state.masks[&mid].vertices.len(), 4);

    let v_added = apply_operation(
        &mut state,
        "masks.vertices.add",
        &json!({"mask_id": mid, "position": {"x": 0.5, "y": 0.1}}),
    )
    .expect("vertex add");
    let vid = v_added["vertex"]["id"].as_str().expect("vid").to_owned();

    apply_operation(
        &mut state,
        "masks.vertices.update",
        &json!({"mask_id": mid, "vertex_id": vid, "position": {"x": 0.6, "y": 0.2}}),
    )
    .expect("vertex update");
    apply_operation(
        &mut state,
        "masks.geometry.round",
        &json!({"mask_id": mid, "radius": 12.0}),
    )
    .expect("round");
    assert!((state.masks[&mid].roundness - 12.0).abs() < 1e-6);

    apply_operation(
        &mut state,
        "masks.vertices.remove",
        &json!({"mask_id": mid, "vertex_id": vid}),
    )
    .expect("remove added");
    apply_operation(
        &mut state,
        "masks.vertices.remove",
        &json!({"mask_id": mid, "vertex_id": "v-4"}),
    )
    .expect("remove to 3");
    let err = apply_operation(
        &mut state,
        "masks.vertices.remove",
        &json!({"mask_id": mid, "vertex_id": "v-3"}),
    )
    .unwrap_err();
    assert_eq!(err.code, "VALIDATION_ERROR");
}

#[test]
fn multicam_cut_record_and_flatten() {
    let mut state = EditorialVisualState::default();
    let mc = apply_operation(
        &mut state,
        "multicam.create",
        &json!({"asset_ids": ["cam-a", "cam-b"], "name": "Interview"}),
    )
    .expect("mc create");
    let mcid = mc["multicam"]["id"].as_str().expect("mcid").to_owned();

    let assembled = apply_operation(
        &mut state,
        "timeline.assemble",
        &json!({"asset_ids": ["cam-a"], "sequence_id": "seq-1"}),
    )
    .expect("assemble");
    let cid = assembled["assembled_clips"][0]
        .as_str()
        .expect("cid")
        .to_owned();
    if let Some(c) = state.clips.get_mut(&cid) {
        c.multicam_id = Some(mcid.clone());
        c.multicam_enabled = true;
    }

    let pass = apply_operation(
        &mut state,
        "multicam.record.start",
        &json!({"sequence_id": "seq-1", "clip_ids": [cid], "start_time": 0.0}),
    )
    .expect("start pass");
    let pid = pass["pass"]["id"].as_str().expect("pid").to_owned();

    apply_operation(
        &mut state,
        "multicam.angles.cut",
        &json!({"clip_id": cid, "angle_id": "angle-2", "at": 2.0, "pass_id": pid}),
    )
    .expect("cut");
    let stopped = apply_operation(
        &mut state,
        "multicam.record.stop",
        &json!({"pass_id": pid, "commit": true}),
    )
    .expect("stop");
    assert_eq!(stopped["decisions"].as_array().map(Vec::len), Some(1));

    apply_operation(&mut state, "multicam.flatten", &json!({"clip_ids": [cid]})).expect("flatten");
    assert_eq!(state.clips[&cid].asset_id, "cam-b");
    assert!(state.multicam_groups[&mcid].flattened);
}

#[test]
fn proxy_attach_detach_and_marker_csv_export() {
    let mut state = EditorialVisualState::default();
    let imp = apply_operation(
        &mut state,
        "assets.import",
        &json!({"authorized_inputs": ["/media/hero.mov"]}),
    )
    .expect("import");
    let aid = imp["imported_asset_ids"][0]
        .as_str()
        .expect("aid")
        .to_owned();

    apply_operation(
        &mut state,
        "proxies.attach",
        &json!({"asset_proxy_pairs": [{"asset_id": aid, "proxy_path": "/proxies/hero.mp4"}]}),
    )
    .expect("attach");
    assert!(state.assets[&aid].proxy_id.is_some());

    apply_operation(&mut state, "proxies.detach", &json!({"asset_ids": [aid]})).expect("detach");
    assert!(state.assets[&aid].proxy_id.is_none());

    apply_operation(
        &mut state,
        "markers.update",
        &json!({"scope": "sequence", "target_id": "seq-1", "time": 3.5, "name": "Cut, \"Here\""}),
    )
    .expect("marker");
    let exported = apply_operation(&mut state, "markers.export", &json!({"scope": "sequence"}))
        .expect("export markers");
    let csv = exported["csv"].as_str().expect("csv");
    assert!(csv.contains("\"Cut, \"\"Here\"\"\""));
    assert_eq!(exported["count"], 1);
}

#[test]
fn proxy_attach_rejects_invalid_batch_without_mutation() {
    let mut state = EditorialVisualState::default();
    let imported = apply_operation(
        &mut state,
        "assets.import",
        &json!({"authorized_inputs": ["/media/hero.mov"]}),
    )
    .expect("import");
    let aid = imported["imported_asset_ids"][0]
        .as_str()
        .expect("asset id")
        .to_owned();
    let before = state.clone();

    for invalid in [
        json!({"asset_id": "missing-asset", "proxy_path": "/proxies/missing.mp4"}),
        json!({"asset_id": aid}),
        json!({"asset_id": aid, "proxy_path": "  "}),
    ] {
        let result = apply_operation(
            &mut state,
            "proxies.attach",
            &json!({"asset_proxy_pairs": [
                {"asset_id": aid, "proxy_path": "/proxies/hero.mp4"},
                invalid
            ]}),
        );
        assert!(result.is_err());
        assert_eq!(state, before, "invalid batch must not mutate state");
    }
}
