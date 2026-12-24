//! Broad happy-path and validation-error round-trip tests across all 11 `mandate` handler files.
use super::app_workspace::{AppWorkspaceState, apply_operation as apply_app};
use super::editorial_visual::{EditorialVisualState, apply_operation as apply_ed};
use serde_json::{Value, from_str};

fn app_ok(s: &mut AppWorkspaceState, id: &str, raw: &str) -> Value {
    let p: Value = from_str(raw).unwrap();
    apply_app(s, id, &p).unwrap_or_else(|e| panic!("{id} failed: {}: {}", e.code, e.message))
}

fn app_err(s: &mut AppWorkspaceState, id: &str, raw: &str, code: &str) {
    let p: Value = from_str(raw).unwrap();
    assert_eq!(apply_app(s, id, &p).unwrap_err().code, code, "{id}");
}

fn ed_ok(s: &mut EditorialVisualState, id: &str, raw: &str) -> Value {
    let p: Value = from_str(raw).unwrap();
    apply_ed(s, id, &p).unwrap_or_else(|e| panic!("{id} failed: {}: {}", e.code, e.message))
}

fn ed_err(s: &mut EditorialVisualState, id: &str, raw: &str, code: &str) {
    let p: Value = from_str(raw).unwrap();
    assert_eq!(apply_ed(s, id, &p).unwrap_err().code, code, "{id}");
}

fn sub(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = template.to_owned();
    for (k, v) in vars {
        out = out.replace(k, v);
    }
    out
}

fn id_of(v: &Value, a: &str, b: &str) -> String {
    v[a][b].as_str().unwrap().to_owned()
}

fn run_script(s: &mut AppWorkspaceState, script: &str) {
    for line in script.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (id, raw) = line.split_once('|').unwrap_or((line, "{}"));
        app_ok(s, id, raw);
    }
}

fn ed_script(s: &mut EditorialVisualState, vars: &[(&str, &str)], script: &str) {
    for line in script.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (id, tmpl) = line.split_once('|').unwrap_or((line, "{}"));
        ed_ok(s, id, &sub(tmpl, vars));
    }
}

#[test]
fn app_core_settings_cache_bins_and_jobs_validation_and_happy_paths() {
    let mut s = AppWorkspaceState::default();
    let no_lic = app_ok(&mut s, "app.about", r#"{"include_licenses":false}"#);
    assert!(no_lic.get("attributions").is_none());
    assert!(
        app_ok(&mut s, "app.about", "{}")
            .get("attributions")
            .is_some()
    );
    for p in ["repository", "issues", "docs", "other"] {
        let raw = format!(r#"{{"purpose":"{p}"}}"#);
        assert!(app_ok(&mut s, "help.links.inspect", &raw)["url"].is_string());
    }
    run_script(
        &mut s,
        r#"
        doctor.metrics|{"scope":"cache"}
        doctor.report|{"scope":"all"}
        internal.trim_clock.advance|{"session_id":"t1"}
        search.query|{"query":"numera"}
        settings.schema
        settings.get
        settings.reset
        "#,
    );
    app_err(&mut s, "settings.update", "{}", "VALIDATION_ERROR");
    let empty_key = r#"{"changes":{"":1}}"#;
    app_err(&mut s, "settings.update", empty_key, "VALIDATION_ERROR");
    let custom_key = r#"{"changes":{"custom.flag":true}}"#;
    assert_eq!(
        app_ok(&mut s, "settings.update", custom_key)["values"]["custom.flag"],
        true
    );
    s.cache_entries.insert("a/1".into(), 100);
    s.cache_entries.insert("b/2".into(), 200);
    assert_eq!(app_ok(&mut s, "cache.inspect", "{}")["total_bytes"], 300);
    app_ok(&mut s, "cache.prune", r#"{"unused_only":true}"#);
    assert_eq!(app_ok(&mut s, "bins.update", "{}")["updated"], false);
    assert_eq!(app_ok(&mut s, "bins.search.update", "{}")["updated"], false);
    let miss_b = r#"{"bin_id":"missing"}"#;
    app_err(&mut s, "bins.update", miss_b, "OBJECT_NOT_FOUND");
    app_err(&mut s, "bins.search.update", miss_b, "OBJECT_NOT_FOUND");
    run_script(
        &mut s,
        r#"
        bins.add_from_items|{"bin_id":"b1","name":"Raw"}
        bins.remove|{"bin_id":"b1"}
        jobs.dispatch.update|{"dispatch_enabled":false}
        jobs.priority.update|{"job_id":"j2","priority":5}
        "#,
    );
    assert_eq!(app_ok(&mut s, "jobs.history.hide", "{}")["hidden"], false);
    let h1 = app_ok(&mut s, "jobs.history.hide", r#"{"job_id":"j1"}"#);
    assert_eq!(h1["hidden"], true);
    app_ok(
        &mut s,
        "jobs.history.hide",
        r#"{"job_id":"j2","terminal_only":false}"#,
    );
}

#[test]
fn app_presets_shortcuts_and_projects_round_trips_and_errors() {
    let mut s = AppWorkspaceState::default();
    let ql = r#"{"query":"numera"}"#;
    assert_eq!(app_ok(&mut s, "labels.presets.list", ql)["count"], 1);
    app_ok(
        &mut s,
        "labels.presets.import",
        r#"{"preset_id":"cool","name":"Cool"}"#,
    );
    let dup = r#"{"preset_id":"cool","conflict_policy":"error"}"#;
    app_err(&mut s, "labels.presets.import", dup, "OBJECT_CONFLICT");
    let miss = r#"{"preset_id":"missing"}"#;
    app_err(&mut s, "labels.presets.export", miss, "OBJECT_NOT_FOUND");
    assert_eq!(
        app_ok(&mut s, "labels.presets.remove", "{}")["removed"],
        false
    );
    app_ok(&mut s, "labels.presets.remove", r#"{"preset_id":"cool"}"#);
    assert_eq!(app_ok(&mut s, "presets.rename", "{}")["renamed"], false);
    assert_eq!(app_ok(&mut s, "presets.favorite", "{}")["updated"], false);
    app_err(&mut s, "presets.rename", miss, "OBJECT_NOT_FOUND");
    app_err(&mut s, "presets.favorite", miss, "OBJECT_NOT_FOUND");
    app_ok(
        &mut s,
        "presets.import",
        r#"{"preset_id":"p1","name":"Export 1"}"#,
    );
    let pdup = r#"{"preset_id":"p1","conflict_policy":"error"}"#;
    app_err(&mut s, "presets.import", pdup, "OBJECT_CONFLICT");
    assert_eq!(app_ok(&mut s, "presets.export", "{}")["count"], 1);
    let pf = r#"{"preset_ids":["p1"]}"#;
    assert_eq!(app_ok(&mut s, "presets.export", pf)["count"], 1);
    app_ok(&mut s, "presets.apply", r#"{"preset_id":"p1"}"#);
    assert_eq!(
        app_ok(&mut s, "presets.preview_plan", pf)["plan_only"],
        true
    );
    assert_eq!(app_ok(&mut s, "presets.list", "{}")["count"], 1);
    assert_eq!(
        app_ok(&mut s, "shortcuts.history.undo", "{}")["undone"],
        false
    );
    assert_eq!(
        app_ok(&mut s, "shortcuts.history.redo", "{}")["redone"],
        false
    );
    run_script(
        &mut s,
        r#"
        shortcuts.presets.list
        shortcuts.presets.import|{"preset_id":"k1","name":"Alt","overrides":{"custom.a":"Ctrl+Alt+9"},"activate":true}
        shortcuts.presets.export|{"preset_id":"k1"}
        shortcuts.inspect|{"command_id":"custom.a"}
        shortcuts.conflicts
        shortcuts.remove|{"command_id":"custom.a"}
        projects.open|{"project_id":"p1"}
        projects.save_as|{"project_id":"p1","new_project_id":"p2"}
        projects.save_copy|{"project_id":"p1","copy_project_id":"p3"}
        projects.save_many|{"project_ids":["p1","p2"]}
        projects.revert|{"project_id":"p1"}
        projects.recover|{"project_id":"p1"}
        projects.recovery.list
        projects.recovery.discard|{"project_id":"p1"}
        projects.checkpoints.create|{"project_id":"p1"}
        projects.checkpoints.list|{"project_id":"p1"}
        projects.checkpoints.status|{"project_id":"p1"}
        projects.settings.update|{"project_id":"p1","settings":{"fps":24}}
        projects.storage.update|{"project_id":"p1","storage":{"cache":"/tmp"}}
        projects.ingest.update|{"project_id":"p1","enabled":true,"action":"transcode"}
        projects.package_plan|{"project_id":"p1"}
        projects.export_subset|{"project_id":"p1","item_ids":["a1"]}
        projects.templates.list|{"query":"demo"}
        projects.close|{"project_id":"p1","save_or_discard_policy":"save"}
        projects.close|{"project_id":"p2","save_or_discard_policy":"discard"}
        projects.close_many|{"project_ids":["p3"]}
        "#,
    );
    app_err(&mut s, "shortcuts.presets.export", miss, "OBJECT_NOT_FOUND");
    app_err(&mut s, "shortcuts.presets.apply", miss, "OBJECT_NOT_FOUND");
    let bi = r#"{"preset_id":"numera_default"}"#;
    app_err(&mut s, "shortcuts.presets.remove", bi, "VALIDATION_ERROR");
    let mt = r#"{"template_id":"missing"}"#;
    app_err(
        &mut s,
        "projects.create_from_template",
        mt,
        "OBJECT_NOT_FOUND",
    );
}

#[test]
fn app_ui_views_arrangements_tabs_timeline_and_trim_round_trips() {
    let mut s = AppWorkspaceState::default();
    let arr_in = r#"{"arrangement_id":"a1","name":"Grid"}"#;
    assert!(app_ok(&mut s, "ui.asset_arrangements.save", arr_in)["arrangement"].is_object());
    app_err(
        &mut s,
        "ui.asset_arrangements.apply",
        r#"{"arrangement_id":"m"}"#,
        "OBJECT_NOT_FOUND",
    );
    run_script(
        &mut s,
        r#"
        ui.asset_arrangements.get|{"arrangement_id":"a1"}
        ui.asset_arrangements.list|{"query":"grid"}
        ui.asset_arrangements.apply|{"arrangement_id":"a1","view_id":"v1"}
        ui.asset_arrangements.update|{"view_id":"v1"}
        ui.asset_arrangements.align|{"view_id":"v1"}
        ui.asset_arrangements.options|{"view_id":"v1"}
        ui.asset_arrangements.reset|{"view_id":"v1"}
        ui.asset_arrangements.stack|{"view_id":"v1"}
        ui.asset_arrangements.unstack|{"view_id":"v1"}
        ui.asset_arrangements.remove|{"arrangement_id":"a1"}
        ui.asset_columns.list
        ui.asset_columns.update|{"columns":[{"id":"name"}]}
        ui.asset_views.update|{"view_id":"v1","mode":"grid"}
        ui.asset_views.get|{"view_id":"v1"}
        ui.asset_view_presets.save|{"preset_id":"vp1","name":"Compact"}
        ui.asset_view_presets.list|{"query":"compact"}
        ui.asset_view_presets.apply|{"preset_id":"vp1"}
        ui.asset_view_presets.rename|{"preset_id":"vp1","name":"Dense"}
        ui.asset_view_presets.remove|{"preset_id":"vp1"}
        ui.assets.reveal|{"asset_id":"a1"}
        ui.media_browser.favorites.update|{"path":"/media"}
        ui.media_browser.settings|{"view_mode":"grid"}
        ui.media_browser.update|{"directory":"/media"}
        ui.media_browser.recents.clear
        ui.captions.visibility|{"mode":"hidden"}
        ui.markers.filter|{"colors":"red"}
        ui.focus.set|{"panel_id":"source"}
        ui.focus.navigate|{"direction":"next"}
        ui.graphics.text_edit.begin|{"layer_id":"l1"}
        ui.multicam.page_step|{"delta":1}
        ui.multicam.update|{"layout":"2x2"}
        ui.search.next|{"query":"cut"}
        ui.navigation.caption|{"delta":1}
        ui.navigation.nested|{"delta":1}
        ui.navigation.seek|{"delta":1}
        ui.navigation.step|{"delta":1}
        ui.selection.at_time|{"ids":["c1","c2"]}
        ui.selection.match|{"ids":["c1"]}
        ui.selection.navigate|{"ids":["c1"]}
        ui.selection.set|{"ids":["c1","c2"]}
        ui.sequence_tabs.update|{"sequence_id":"s1","action":"open"}
        ui.sequence_tabs.update|{"sequence_id":"s2","action":"open"}
        ui.sequence_tabs.update|{"sequence_id":"s1","action":"close_others"}
        ui.sequence_tabs.update|{"sequence_id":"s1","action":"close"}
        ui.source_tabs.update|{"asset_id":"a1","action":"open"}
        ui.source_tabs.update|{"action":"close_all"}
        ui.source.inspect|{"source_tab_id":"a1"}
        ui.timeline.settings|{"snapping":false}
        ui.timeline.targeting.shift|{"visual_direction":"down"}
        ui.timeline.targeting.update|{"source_patches":["v1"]}
        ui.timeline.track_heights.update|{"explicit_heights":{"v1":96}}
        ui.timeline.viewport.update|{"scale":2.5,"anchor_time":100}
        ui.transcripts.navigate|{"direction":"next"}
        ui.transcripts.update|{"unit":"word"}
        ui.trim.selection.update|{"edit_points":["ep1"]}
        ui.trim.inspect
        "#,
    );
    let mp = r#"{"preset_id":"missing"}"#;
    app_err(
        &mut s,
        "ui.asset_view_presets.apply",
        mp,
        "OBJECT_NOT_FOUND",
    );
    app_err(
        &mut s,
        "ui.asset_view_presets.rename",
        mp,
        "OBJECT_NOT_FOUND",
    );
    let play = app_ok(
        &mut s,
        "ui.trim.playback.update",
        r#"{"rate":1.0,"action":"play"}"#,
    );
    let stop = app_ok(&mut s, "ui.trim.playback.update", r#"{"action":"stop"}"#);
    assert_eq!(
        (&play["trim"]["active"], &stop["trim"]["active"]),
        (&Value::from(true), &Value::from(false))
    );
}

#[test]
fn editorial_assets_round_trips_and_validation_errors() {
    let mut s = EditorialVisualState::default();
    let imp_in = r#"{"authorized_inputs":["/a.mov","/b.mov"],"sequence_id":"seq-1"}"#;
    let imp = ed_ok(&mut s, "assets.import_and_place", imp_in);
    let a1 = imp["imported_asset_ids"][0].as_str().unwrap().to_owned();
    let a2 = imp["imported_asset_ids"][1].as_str().unwrap().to_owned();
    let stale = format!(r#"{{"expected_revision":999,"item_id":"{a1}","name":"X"}}"#);
    ed_err(&mut s, "assets.rename", &stale, "STALE_REVISION");
    let g_in = r##"{"generator":"color_matte","color":"#112233","duration":4.0}"##;
    let gid = id_of(&ed_ok(&mut s, "assets.generators.add", g_in), "asset", "id");
    ed_err(
        &mut s,
        "assets.generators.update",
        r#"{"asset_id":"m"}"#,
        "VALIDATION_ERROR",
    );
    ed_err(
        &mut s,
        "assets.luts.import",
        r#"{"name":"B","format":"png"}"#,
        "VALIDATION_ERROR",
    );
    let lid = id_of(
        &ed_ok(
            &mut s,
            "assets.luts.import",
            r#"{"name":"F","format":"3dl"}"#,
        ),
        "lut",
        "id",
    );
    let sub_in = format!(r#"{{"asset_id":"{a1}","in_time":1.0,"out_time":5.0}}"#);
    let sub_id = id_of(
        &ed_ok(&mut s, "assets.subclips.add", &sub_in),
        "subclip",
        "id",
    );
    ed_err(
        &mut s,
        "assets.subclips.update",
        r#"{"subclip_id":"m"}"#,
        "OBJECT_NOT_FOUND",
    );
    let vars = [
        ("$a1", a1.as_str()),
        ("$a2", a2.as_str()),
        ("$g", gid.as_str()),
        ("$l", lid.as_str()),
        ("$s", sub_id.as_str()),
    ];
    ed_script(
        &mut s,
        &vars,
        r##"
        assets.audio_mapping.update|{"asset_ids":["$a1"],"channel_layout":"mono"}
        assets.audio_mapping.split|{"asset_ids":["$a1"]}
        assets.availability.inspect|{"asset_ids":["$a1"]}
        assets.availability.scan
        assets.browser.list|{"relative_directory":"raw","filter":"mov"}
        assets.browser.roots
        assets.color.inspect|{"asset_id":"$a1"}
        assets.consolidate_references
        assets.fonts.list|{"family_query":"vazir"}
        assets.fonts.replace|{"from_family":"DejaVu Sans","to_family":"Vazirmatn"}
        assets.fonts.used
        assets.generators.update|{"asset_id":"$g","color":"#445566"}
        assets.graphics.promote|{"graphic_clip_id":"gc1","name":"LT"}
        assets.interpretation.update|{"asset_ids":["$a1"],"source_color_override":"rec2020_pq"}
        assets.labels.update|{"target_ids":["$a1"],"label_id":"amber"}
        assets.luts.list
        assets.luts.export|{"lut_id":"$l"}
        assets.luts.remove|{"lut_id":"$l"}
        assets.merge_av|{"name":"M","asset_ids":["$a1","$a2"]}
        assets.metadata.import_sidecar|{"asset_ids":["$a1"],"authorized_sidecar_ids":["s.xmp"]}
        assets.move_to_bin|{"item_ids":["$a1"],"destination_bin_id":"bin-a"}
        assets.offline.add|{"name":"Off","source_hint":"/off.mov"}
        assets.offline.update|{"asset_ids":["$a1"],"offline":true}
        assets.poster.update|{"asset_id":"$a1","source_time":1.25}
        assets.prune_references
        assets.query|{"bin_id":"bin-a","query":"a"}
        assets.refresh|{"asset_ids":["$a1"]}
        assets.relink_plan|{"asset_ids":["$a1"]}
        assets.rename|{"item_id":"$a1","name":"Hero"}
        assets.replace_source|{"asset_id":"$a1","replacement_asset_id":"$a2"}
        assets.search_files|{"authorized_roots":["/media"]}
        assets.source_settings.inspect|{"asset_id":"$a1"}
        assets.subclips.update|{"subclip_id":"$s","in_time":2.0,"convert_to_master":true}
        assets.timecode.update|{"asset_id":"$a1","start_timecode_or_frame":"01:00:00:00","rate":25.0,"tape_name":"T1"}
        assets.timecode.update|{"asset_id":"$a1","reset":true}
        assets.remove|{"item_ids":["$a2"]}
        "##,
    );
}

#[test]
fn editorial_clips_timeline_seq_tracks_and_transitions_round_trips() {
    let mut s = EditorialVisualState::default();
    let sid = id_of(
        &ed_ok(
            &mut s,
            "sequences.create_from_assets",
            r#"{"asset_ids":["a1","a2"],"name":"Main"}"#,
        ),
        "sequence",
        "id",
    );
    let tr_in = format!(r#"{{"sequence_id":"{sid}","video_count":1,"audio_count":1}}"#);
    let tid = ed_ok(&mut s, "tracks.add", &tr_in)["added_track_ids"][0]
        .as_str()
        .unwrap()
        .to_owned();
    let asm = ed_ok(
        &mut s,
        "timeline.assemble",
        &format!(r#"{{"asset_ids":["a1","a2"],"sequence_id":"{sid}"}}"#),
    );
    let c1 = asm["assembled_clips"][0].as_str().unwrap().to_owned();
    let c2 = asm["assembled_clips"][1].as_str().unwrap().to_owned();
    let trans_in =
        format!(r#"{{"sequence_id":"{sid}","media_kind":"video","left_clip_id":"{c1}"}}"#);
    let tr_id = id_of(
        &ed_ok(&mut s, "transitions.add", &trans_in),
        "transition",
        "id",
    );
    let vars = [
        ("$sid", sid.as_str()),
        ("$tid", tid.as_str()),
        ("$c1", c1.as_str()),
        ("$c2", c2.as_str()),
        ("$tr", tr_id.as_str()),
    ];
    ed_script(
        &mut s,
        &vars,
        r#"
        sequences.color.update|{"sequence_id":"$sid","working_space":"rec2020_pq","tone_map":"hable","output_policy":"sdr"}
        sequences.edit_policy.update|{"sequence_id":"$sid","ripple_markers":true}
        sequences.extract_subsequence|{"sequence_id":"$sid","name":"Sub"}
        sequences.simplify|{"sequence_id":"$sid","new_name":"Simple"}
        sequences.update|{"sequence_id":"$sid","name":"Main v2"}
        tracks.update|{"track_ids":["$tid"],"name":"Overlay","locked":true}
        tracks.remove|{"track_ids":["$tid"]}
        sequences.nest|{"clip_ids":["$c1"],"new_name":"Nested"}
        clips.attributes.apply|{"clip_ids":["$c1"],"attribute_mask":["motion"]}
        clips.attributes.reset|{"clip_ids":["$c1"],"attribute_mask":["motion"]}
        clips.copy|{"clipboard_id":"cb1","target_ids":["$c1"]}
        clips.paste|{"clipboard_id":"cb1","sequence_id":"$sid"}
        clips.duplicate|{"target_ids":["$c1"]}
        clips.duration.reset|{"graphic_clip_ids":["$c1"]}
        clips.extend_nearest_edit|{"edit_points":["$c1"]}
        clips.fields.update|{"clip_ids":["$c1"],"dominance":"upper","processing":"deinterlace"}
        clips.geometry.update|{"clip_ids":["$c1"],"mode":"fill"}
        clips.groups.update|{"clip_ids":["$c1","$c2"]}
        clips.hold|{"clip_ids":["$c1"],"enabled":true}
        clips.insert_hold|{"clip_id":"$c1"}
        clips.interpolation.update|{"clip_ids":["$c1"],"mode":"optical_flow"}
        clips.links.update|{"clip_ids":["$c1","$c2"]}
        clips.move_tracks|{"clip_ids":["$c1"],"visual_direction":"up"}
        clips.retime|{"clip_ids":["$c1"],"speed":2.0,"direction":"reverse"}
        clips.replace_source|{"clip_ids":["$c1"],"new_asset_id":"a2"}
        clips.synchronize|{"clip_ids":["$c1","$c2"],"reference_clip":"$c1"}
        clips.update|{"clip_or_asset_id":"$c1","name":"Hero Clip"}
        timeline.match_frame|{"clip_id":"$c1"}
        timeline.reverse_match_frame|{"asset_id":"a2","source_time":0.0}
        timeline.through_edits.list|{"sequence_id":"$sid"}
        clips.join_through_edits|{"sequence_id":"$sid"}
        timeline.close_gaps|{"sequence_id":"$sid"}
        clips.cut|{"clipboard_id":"cb2","target_ids":["$c2"]}
        timeline.remove|{"target_ids":["$c1"]}
        timeline.remove_range|{"start":0.0,"end":1.0}
        transitions.update|{"transition_id":"$tr","alignment":"start","duration":1.5}
        transitions.apply_defaults|{"media_kind":"video","clip_ids_or_edit_points":["$c1"]}
        transitions.defaults.update|{"media_kind":"video","capability_id":"nw.transition.dip_black"}
        transitions.remove|{"transition_ids":["$tr"]}
        "#,
    );
    ed_err(
        &mut s,
        "clips.insert_hold",
        r#"{"clip_id":"m"}"#,
        "OBJECT_NOT_FOUND",
    );
    ed_err(
        &mut s,
        "timeline.match_frame",
        r#"{"clip_id":"m"}"#,
        "OBJECT_NOT_FOUND",
    );
    ed_err(
        &mut s,
        "transitions.update",
        r#"{"transition_id":"m"}"#,
        "OBJECT_NOT_FOUND",
    );
    ed_err(
        &mut s,
        "transitions.apply_defaults",
        r#"{"media_kind":"bogus"}"#,
        "OBJECT_NOT_FOUND",
    );
    let bad_t = r#"{"media_kind":"video","capability_id":"bad"}"#;
    ed_err(
        &mut s,
        "transitions.defaults.update",
        bad_t,
        "VALIDATION_ERROR",
    );
}

#[test]
fn editorial_graphics_masks_multicam_previews_and_capture_round_trips() {
    let mut s = EditorialVisualState::default();
    let l1_in = r#"{"graphic_id_or_placement":"gfx-1","kind":"text","text":"Title"}"#;
    let l1 = id_of(&ed_ok(&mut s, "graphics.layers.add", l1_in), "layer", "id");
    let l2_in = r#"{"graphic_id_or_placement":"gfx-1","kind":"shape"}"#;
    let l2 = id_of(&ed_ok(&mut s, "graphics.layers.add", l2_in), "layer", "id");
    ed_err(
        &mut s,
        "graphics.constraints.update",
        r#"{"layer_id":"m"}"#,
        "OBJECT_NOT_FOUND",
    );
    let self_ref = format!(r#"{{"layer_id":"{l1}","reference_layer_or_frame":"{l1}"}}"#);
    ed_err(
        &mut s,
        "graphics.constraints.update",
        &self_ref,
        "VALIDATION_ERROR",
    );
    for a in ["left", "center_x", "top", "center_y", "bottom"] {
        let p = format!(r#"{{"layer_ids":["{l1}","{l2}"],"alignment":"{a}"}}"#);
        ed_ok(&mut s, "graphics.layers.align", &p);
    }
    for r in ["front", "back", "forward", "backward"] {
        let p = format!(r#"{{"layer_ids":["{l1}","{l2}"],"relative_position":"{r}"}}"#);
        ed_ok(&mut s, "graphics.layers.reorder", &p);
    }
    let tpl_id = id_of(
        &ed_ok(
            &mut s,
            "graphics.templates.export",
            r#"{"graphic_id":"gfx-1","name":"Hero"}"#,
        ),
        "template",
        "id",
    );
    let mid = id_of(
        &ed_ok(&mut s, "masks.add", r#"{"target_effect_or_clip_id":"c1"}"#),
        "mask",
        "id",
    );
    let mcid = id_of(
        &ed_ok(
            &mut s,
            "multicam.create",
            r#"{"asset_ids":["ca","cb"],"name":"Studio"}"#,
        ),
        "multicam",
        "id",
    );
    let cap_id = id_of(
        &ed_ok(
            &mut s,
            "capture.start",
            r#"{"sequence_id":"seq-1","track_id":"a1"}"#,
        ),
        "capture",
        "id",
    );
    let vars = [
        ("$l1", l1.as_str()),
        ("$l2", l2.as_str()),
        ("$tpl", tpl_id.as_str()),
        ("$mask", mid.as_str()),
        ("$mc", mcid.as_str()),
        ("$cap", cap_id.as_str()),
    ];
    ed_script(
        &mut s,
        &vars,
        r##"
        graphics.constraints.update|{"layer_id":"$l1","reference_layer_or_frame":"frame","edges":["left"]}
        graphics.controls.update|{"graphic_instance_id":"gfx-1","controls":{"accent":"#00ff00"}}
        graphics.controls.inspect|{"graphic_instance_id":"gfx-1"}
        graphics.from_captions|{"cue_ids":["cue-1"]}
        graphics.inspect|{"graphic_id":"gfx-1"}
        graphics.layers.update|{"layer_ids":["$l1"],"color":"#ff0000"}
        graphics.layers.reset|{"layer_ids":["$l1"]}
        graphics.objects.translate|{"explicit_graphic_layer_or_clip_ids":["$l1"],"dx":10.0,"dy":-5.0}
        graphics.roll.update|{"graphic_id":"gfx-1","direction":"up","duration":6.0}
        graphics.time_regions.update|{"graphic_id":"gfx-1","protected_intro":1.0,"protected_outro":1.0}
        graphics.text_layout.update|{"layer_id":"$l1","type":"point","wrap_policy":"none"}
        graphics.text_style.adjust|{"text_layer_ids":["$l1"],"delta_units":2.0}
        graphics.templates.import|{"name":"Imported"}
        graphics.templates.list|{"query":"hero"}
        graphics.templates.apply|{"template_id":"$tpl"}
        graphics.templates.preview_plan|{"template_id":"$tpl","time":1.0}
        graphics.templates.remove|{"template_id":"$tpl"}
        graphics.layers.remove|{"layer_ids":["$l2"]}
        masks.list|{"target_id":"c1"}
        masks.update|{"mask_id":"$mask","feather":8.0,"inverted":true}
        masks.transform|{"mask_ids":["$mask"],"dx":5.0,"dy":5.0}
        masks.remove|{"mask_id":"$mask"}
        multicam.inspect|{"multicam_id":"$mc"}
        multicam.audio_policy.update|{"multicam_id":"$mc","mode":"all_cameras"}
        multicam.cameras.update|{"multicam_id":"$mc","cameras":[{"id":"angle-1","enabled":true}]}
        multicam.angles.select|{"clip_ids":["c1"],"angle_id":"angle-2"}
        multicam.clips.update|{"clip_ids":["c1"],"enabled":true}
        previews.render_plan|{"sequence_id":"seq-1","start":0.0,"end":5.0}
        previews.cache.status|{"sequence_id":"seq-1"}
        previews.cache.prune|{"sequence_id":"seq-1"}
        previews.multicam.request|{"camera_ids_on_page":["angle-1","angle-2"]}
        previews.settings.update|{"phase":"paused","scale":"1/1"}
        previews.source_policy.update|{"use_proxies":true}
        previews.transport.update|{"playing":true}
        proxies.create_plan|{"asset_ids":["a1"],"preset_id":"h264_720p"}
        analysis.audio.peak|{"clip_ids":["c1"]}
        analysis.masks.track_plan|{"mask_id":"m1","sampling_step":0.5}
        analysis.waveform.plan|{"asset_ids":["a1"]}
        capabilities.list|{"query":"blur"}
        capture.settings|{"device_id":"mic1","name":"VO","preroll":1.0,"postroll":0.5,"cue_policy":"beep"}
        capture.synchronize|{"capture_id":"$cap","actual_playback_start":2.1}
        capture.stop|{"capture_id":"$cap","stop_time":8.0}
        color.chain.update|{"clip_ids":["c1"],"slot":"creative","lut_id_or_none":"l1"}
        color.chain.update|{"clip_ids":["c1"],"slot":"output","lut_id_or_none":"l2"}
        color.match.plan|{"clip_id":"c1","reference_asset_or_sequence_id":"a1"}
        color.spaces.list|{"usage":"hdr_video"}
        interchange.export|{"sequence_id":"seq-1","format":"otio"}
        interchange.import|{"format":"aaf"}
        source_marks.update|{"scope":"source","action":"in","time":1.0}
        source_marks.update|{"scope":"source","action":"out","time":4.0}
        source_marks.update|{"scope":"source","action":"clear"}
        "##,
    );
    ed_err(
        &mut s,
        "graphics.templates.remove",
        &format!(r#"{{"template_id":"{tpl_id}"}}"#),
        "OBJECT_NOT_FOUND",
    );
    ed_err(
        &mut s,
        "masks.remove",
        &format!(r#"{{"mask_id":"{mid}"}}"#),
        "OBJECT_NOT_FOUND",
    );
    ed_err(
        &mut s,
        "masks.vertices.update",
        &format!(r#"{{"mask_id":"{mid}","vertex_id":"missing"}}"#),
        "OBJECT_NOT_FOUND",
    );
    ed_err(
        &mut s,
        "capture.synchronize",
        r#"{"capture_id":"missing"}"#,
        "OBJECT_NOT_FOUND",
    );
    ed_err(
        &mut s,
        "capture.stop",
        r#"{"capture_id":"missing"}"#,
        "OBJECT_NOT_FOUND",
    );
}
