use nw_domain::mandate::app_workspace::AppWorkspaceState;
use serde_json::json;

use super::{STATE_FILE, dispatch, load_json, save_json, state_path};

#[test]
fn dispatch_and_atomic_persistence_roundtrip() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = state_path(dir.path());
    assert!(path.ends_with(STATE_FILE));

    let mut state = load_json(&path).expect("missing file yields default");
    state.cache_entries.insert("proxy/a.mp4".into(), 1024);
    state.cache_entries.insert("proxy/b.mp4".into(), 2048);
    state.cache_leases.insert("proxy/a.mp4".into());

    let res = dispatch(
        &mut state,
        "settings.update",
        json!({"changes": {"appearance.theme": "light"}}),
    )
    .expect("settings.update");
    assert_eq!(res["updated_keys"], json!(["appearance.theme"]));

    save_json(&path, &state).expect("save_json");
    let reloaded = load_json(&path).expect("load_json");
    assert_eq!(reloaded.settings["appearance.theme"], json!("light"));
    assert!(reloaded.cache_leases.contains("proxy/a.mp4"));

    let mut reloaded = reloaded;
    let pruned =
        dispatch(&mut reloaded, "cache.prune", json!({"kinds": ["proxy/"]})).expect("cache.prune");
    assert_eq!(pruned["reclaimed_bytes"], json!(2048));
    assert!(reloaded.cache_entries.contains_key("proxy/a.mp4"));
}

#[test]
fn corrupt_file_returns_invalid_record() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = state_path(dir.path());
    std::fs::write(&path, b"{not json").expect("write corrupt");
    let err = load_json(&path).expect_err("must fail on corrupt json");
    assert_eq!(err.code, "INVALID_RECORD");
}

#[test]
fn unknown_command_rejected() {
    let mut state = AppWorkspaceState::default();
    let err = dispatch(&mut state, "nope.missing", json!({})).expect_err("must reject");
    assert_eq!(err.code, "UNKNOWN_COMMAND");
}
