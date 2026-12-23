//! Unit tests for Mandate Wave 2A (`app_workspace`): parity, dispatch coverage, and CRUD round-trips.

use std::collections::BTreeSet;

use serde_json::json;

use super::{AppWorkspaceState, apply_operation, ids, lookup, specs};

#[test]
fn specs_have_153_unique_ids_and_short_labels() {
    let all = specs();
    assert_eq!(all.len(), 153, "expected exactly 153 unique specs");
    let mut seen = BTreeSet::new();
    for spec in all {
        assert!(seen.insert(spec.id), "duplicate spec id: {}", spec.id);
        assert!(
            spec.label.chars().count() <= 64,
            "label exceeds 64 chars for {}: {}",
            spec.id,
            spec.label
        );
        assert!(
            matches!(
                spec.state_class,
                "query" | "bootstrap" | "durable_mutation" | "volatile_session"
            ),
            "invalid state_class for {}: {}",
            spec.id,
            spec.state_class
        );
        assert!(lookup(spec.id).is_some());
    }
    assert_eq!(ids().len(), 153);
}

#[test]
fn all_153_operations_dispatch_without_unknown_command() {
    let mut state = AppWorkspaceState::default();
    for spec in specs() {
        let payload = if spec.id == "settings.update" {
            json!({"changes": {"timeline.snap": false}})
        } else {
            json!({})
        };
        let res = apply_operation(&mut state, spec.id, &payload);
        if let Err(ref err) = res {
            assert_ne!(
                err.code, "UNKNOWN_COMMAND",
                "operation '{}' returned UNKNOWN_COMMAND",
                spec.id
            );
        }
    }
}

#[test]
fn settings_schema_get_update_reset_and_type_check() {
    let mut state = AppWorkspaceState::default();
    let schema = apply_operation(&mut state, "settings.schema", &json!({"category": "cache"}))
        .expect("settings.schema");
    assert!(schema["fields"].as_array().is_some_and(|a| !a.is_empty()));

    let updated = apply_operation(
        &mut state,
        "settings.update",
        &json!({"changes": {"appearance.theme": "light", "autosave.interval_seconds": 120}}),
    )
    .expect("settings.update");
    assert_eq!(updated["updated_keys"].as_array().map(Vec::len), Some(2));

    let got = apply_operation(
        &mut state,
        "settings.get",
        &json!({"keys": ["appearance.theme"]}),
    )
    .expect("settings.get");
    assert_eq!(got["values"]["appearance.theme"], json!("light"));
    assert_eq!(got["provenance"]["appearance.theme"], json!("user"));

    let bad = apply_operation(
        &mut state,
        "settings.update",
        &json!({"changes": {"timeline.snap": "not-a-bool"}}),
    )
    .expect_err("type mismatch must fail");
    assert_eq!(bad.code, "VALIDATION_ERROR");

    apply_operation(
        &mut state,
        "settings.reset",
        &json!({"keys": ["appearance.theme"]}),
    )
    .expect("settings.reset");
    let got_after = apply_operation(
        &mut state,
        "settings.get",
        &json!({"keys": ["appearance.theme"]}),
    )
    .expect("settings.get after reset");
    assert_eq!(got_after["values"]["appearance.theme"], json!("dark"));
    assert_eq!(
        got_after["provenance"]["appearance.theme"],
        json!("default")
    );
}

#[test]
fn cache_prune_never_evicts_leased_entries() {
    let mut state = AppWorkspaceState::default();
    state
        .cache_entries
        .insert("preview/leased.bin".into(), 4096);
    state.cache_entries.insert("preview/free.bin".into(), 2048);
    state.cache_leases.insert("preview/leased.bin".into());

    let inspected = apply_operation(&mut state, "cache.inspect", &json!({"kind": "preview/"}))
        .expect("cache.inspect");
    assert_eq!(inspected["total_bytes"], json!(6144));
    assert_eq!(inspected["leased_bytes"], json!(4096));
    assert_eq!(inspected["eligible_eviction_bytes"], json!(2048));

    let pruned = apply_operation(
        &mut state,
        "cache.prune",
        &json!({"kinds": ["preview/"], "unused_only": true}),
    )
    .expect("cache.prune");
    assert_eq!(pruned["reclaimed_bytes"], json!(2048));
    assert!(state.cache_entries.contains_key("preview/leased.bin"));
    assert!(!state.cache_entries.contains_key("preview/free.bin"));
}

#[test]
fn shortcuts_conflict_detection_undo_redo_and_presets() {
    let mut state = AppWorkspaceState::default();
    let list = apply_operation(&mut state, "shortcuts.list", &json!({})).expect("shortcuts.list");
    assert!(list["count"].as_u64().unwrap_or(0) >= 30);

    // Assigning Ctrl/Command+Z collides with the default Undo binding (Scope::Project).
    let err = apply_operation(
        &mut state,
        "shortcuts.update",
        &json!({
            "command_id": "custom.test_action",
            "chord": "Ctrl/Command+Z",
            "conflict_policy": "reject"
        }),
    )
    .expect_err("must reject conflicting chord");
    assert_eq!(err.code, "SHORTCUT_CONFLICT");

    apply_operation(
        &mut state,
        "shortcuts.update",
        &json!({"command_id": "custom.test_action", "chord": "Ctrl/Command+Alt+Shift+Q"}),
    )
    .expect("non-conflicting update");

    let resolved = apply_operation(
        &mut state,
        "shortcuts.resolve",
        &json!({"chord": "Ctrl/Command+Alt+Shift+Q"}),
    )
    .expect("resolve");
    assert_eq!(resolved["resolved"], json!(true));
    assert_eq!(
        resolved["binding"]["command_id"],
        json!("custom.test_action")
    );

    let muted = apply_operation(
        &mut state,
        "shortcuts.resolve",
        &json!({"chord": "Ctrl/Command+Alt+Shift+Q", "text_input_focus": true}),
    )
    .expect("resolve with text focus");
    assert_eq!(muted["resolved"], json!(false));

    let for_key = apply_operation(
        &mut state,
        "shortcuts.for_key",
        &json!({"physical_or_logical_key": "Q"}),
    )
    .expect("for_key");
    assert_eq!(for_key["count"], json!(1));

    let saved = apply_operation(
        &mut state,
        "shortcuts.presets.save",
        &json!({"name": "My Keys", "preset_id": "my_keys"}),
    )
    .expect("presets.save");
    assert_eq!(saved["preset"]["id"], json!("my_keys"));

    apply_operation(&mut state, "shortcuts.history.undo", &json!({})).expect("undo");
    assert!(!state.shortcut_overrides.contains_key("custom.test_action"));

    apply_operation(&mut state, "shortcuts.history.redo", &json!({})).expect("redo");
    assert!(state.shortcut_overrides.contains_key("custom.test_action"));

    let audit = apply_operation(&mut state, "shortcuts.audit", &json!({})).expect("audit");
    assert_eq!(audit["conflict_count"], json!(0));

    apply_operation(
        &mut state,
        "shortcuts.presets.apply",
        &json!({"preset_id": "numera_default"}),
    )
    .expect("apply default");
    assert!(state.shortcut_overrides.is_empty());

    apply_operation(
        &mut state,
        "shortcuts.presets.remove",
        &json!({"preset_id": "my_keys"}),
    )
    .expect("remove custom preset");
    assert!(!state.shortcut_profiles.contains_key("my_keys"));
}

#[test]
fn labels_presets_bins_and_jobs_roundtrip() {
    let mut state = AppWorkspaceState::default();
    let imp = apply_operation(
        &mut state,
        "labels.presets.import",
        &json!({"preset_id": "warm", "name": "Warm Palette", "colors": {"a": "#f59e0b"}}),
    )
    .expect("labels import");
    assert_eq!(imp["preset"]["id"], json!("warm"));
    let exp = apply_operation(
        &mut state,
        "labels.presets.export",
        &json!({"preset_id": "warm"}),
    )
    .expect("labels export");
    assert_eq!(exp["preset"]["name"], json!("Warm Palette"));
    let builtin_err = apply_operation(
        &mut state,
        "labels.presets.remove",
        &json!({"preset_id": "numera_default"}),
    )
    .expect_err("builtin cannot be removed");
    assert_eq!(builtin_err.code, "VALIDATION_ERROR");

    apply_operation(
        &mut state,
        "presets.save",
        &json!({"preset_id": "h264_web", "name": "H264 Web", "category": "export"}),
    )
    .expect("presets.save");
    apply_operation(
        &mut state,
        "presets.rename",
        &json!({"preset_id": "h264_web", "name": "H264 Social"}),
    )
    .expect("presets.rename");
    apply_operation(
        &mut state,
        "presets.favorite",
        &json!({"preset_id": "h264_web", "favorite": true}),
    )
    .expect("presets.favorite");
    let insp = apply_operation(
        &mut state,
        "presets.inspect",
        &json!({"preset_id": "h264_web"}),
    )
    .expect("presets.inspect");
    assert_eq!(insp["preset"]["name"], json!("H264 Social"));
    assert_eq!(insp["preset"]["favorite"], json!(true));
    apply_operation(
        &mut state,
        "presets.remove",
        &json!({"preset_id": "h264_web"}),
    )
    .expect("presets.remove");

    let bin = apply_operation(
        &mut state,
        "bins.add_from_items",
        &json!({"bin_id": "b1", "name": "Dailies", "item_ids": ["a1", "a2"]}),
    )
    .expect("bins.add_from_items");
    assert_eq!(bin["bin"]["item_ids"], json!(["a1", "a2"]));
    apply_operation(
        &mut state,
        "bins.update",
        &json!({"bin_id": "b1", "name": "Day 1"}),
    )
    .expect("bins.update");
    assert_eq!(state.bins["b1"]["name"], json!("Day 1"));
    apply_operation(
        &mut state,
        "bins.search.add",
        &json!({"bin_id": "sb1", "name": "4K"}),
    )
    .expect("bins.search.add");
    apply_operation(
        &mut state,
        "bins.search.update",
        &json!({"bin_id": "sb1", "name": "4K RAW"}),
    )
    .expect("bins.search.update");
    apply_operation(&mut state, "bins.remove", &json!({"bin_id": "sb1"})).expect("bins.remove");
    assert!(!state.search_bins.contains_key("sb1"));

    state.jobs.insert(
        "j_run".into(),
        json!({"job_id": "j_run", "state": "running"}),
    );
    let hide_err = apply_operation(
        &mut state,
        "jobs.history.hide",
        &json!({"job_id": "j_run", "terminal_only": true}),
    )
    .expect_err("cannot hide running job");
    assert_eq!(hide_err.code, "INVALID_JOB_TRANSITION");
    let retry = apply_operation(
        &mut state,
        "jobs.retry_plan",
        &json!({"prior_job_id": "j_run"}),
    )
    .expect("retry_plan");
    assert_eq!(retry["prior_mutated"], json!(false));
}

#[test]
fn projects_checkpoints_history_and_ui_state_roundtrip() {
    let mut state = AppWorkspaceState::default();
    apply_operation(&mut state, "projects.open", &json!({"project_id": "p1"})).expect("open");
    apply_operation(&mut state, "projects.save", &json!({"project_id": "p1"})).expect("save");
    let cp = apply_operation(
        &mut state,
        "projects.checkpoints.create",
        &json!({"project_id": "p1"}),
    )
    .expect("checkpoint");
    assert_eq!(cp["checkpoint"]["sequence"], json!(1));
    let hist = apply_operation(
        &mut state,
        "projects.history.list",
        &json!({"project_id": "p1"}),
    )
    .expect("history");
    assert_eq!(hist["count"], json!(1));
    apply_operation(&mut state, "projects.undo", &json!({"project_id": "p1"})).expect("undo");
    apply_operation(&mut state, "projects.redo", &json!({"project_id": "p1"})).expect("redo");
    let tpl = apply_operation(
        &mut state,
        "projects.templates.save",
        &json!({"template_id": "t1", "name": "Broadcast"}),
    )
    .expect("template save");
    assert_eq!(tpl["template"]["id"], json!("t1"));
    apply_operation(
        &mut state,
        "projects.create_from_template",
        &json!({"template_id": "t1", "new_project_id": "p2"}),
    )
    .expect("create from template");
    assert!(state.projects.contains_key("p2"));

    apply_operation(
        &mut state,
        "ui.workspaces.apply",
        &json!({"workspace_id": "color"}),
    )
    .expect("workspace apply");
    assert!(state.panels["effects"]);
    apply_operation(
        &mut state,
        "ui.panels.show",
        &json!({"panel_kind": "scopes"}),
    )
    .expect("panel show");
    assert!(state.panels["scopes"]);
    apply_operation(
        &mut state,
        "ui.workspaces.save",
        &json!({"workspace_id": "custom_color", "name": "Custom Color"}),
    )
    .expect("workspace save");
    assert!(state.workspaces.contains_key("custom_color"));

    apply_operation(
        &mut state,
        "ui.guides.add",
        &json!({"monitor_id": "program", "position": 0.33}),
    )
    .expect("guide add");
    apply_operation(
        &mut state,
        "ui.guide_presets.save",
        &json!({"preset_id": "thirds", "name": "Thirds"}),
    )
    .expect("guide preset save");
    apply_operation(
        &mut state,
        "ui.guides.remove",
        &json!({"monitor_id": "program"}),
    )
    .expect("guides remove");
    assert!(state.guides.is_empty());
    apply_operation(
        &mut state,
        "ui.guide_presets.apply",
        &json!({"preset_id": "thirds"}),
    )
    .expect("guide preset apply");
    assert_eq!(state.guides.len(), 1);
}
