//! Real native and WebDriver inputs for the shared multitrack timeline.
#[path = "track_lanes/edge_trim.rs"]
mod edge_trim;
use super::*;

fn observed_edit(observation: &Observation, command: &str) -> Value {
    let mut value = observation.evidence(command);
    let fields: std::collections::BTreeMap<String, Value> =
        serde_json::from_value(value.clone()).unwrap();
    let bytes = serde_json::to_vec(&fields).unwrap();
    value["observation_sha256"] = json!(nw_domain::projects::hash(&bytes));
    value
}

fn viewport_fact(viewport: &Value) -> Value {
    let rows = viewport["items"].as_array().unwrap();
    let bytes = serde_json::to_vec(rows).unwrap();
    json!({"rows": rows.len(), "sha256": nw_domain::projects::hash(&bytes)})
}

async fn lanes_viewport<D: Driver>(driver: &mut D, graph: &Graph) -> Value {
    let tracks = read(driver,"sequences.inspect",json!({"projection":"track_page","sequence_id":graph.sequence,"limit":PAGE,"revision":graph.revision}),Some(&graph.project)).await;
    let tracks = ids(&tracks);
    assert_eq!(
        tracks.len(),
        3,
        "The captured fixture includes two picture tracks and one audio track"
    );
    read(driver,"sequences.inspect",json!({"projection":"viewport","sequence_id":graph.sequence,"track_ids":tracks,"range":range(0,8),"limit":PAGE,"revision":graph.revision}),Some(&graph.project)).await
}

pub(super) async fn run<D: Driver>(driver: &mut D, graph: &mut Graph, first: &Value) {
    let first_id = id(&first["id"]);
    let (undo_x, undo_y) = if driver.browser() {
        (398, 128)
    } else {
        (396, TIMELINE_TOOLBAR_Y)
    };
    // Both 1440 × 861 captures paint the unarmed Solid C clip at this height.
    let from = (448, 262);
    let to = (493, 262);
    let (x, y) =
        painted_gaps::toolbar_label(driver, "track-lanes-before-toggle", "Track lanes").await;
    activate(driver, x, y, "projects.list", 8).await;
    painted_gaps::toolbar_label(driver, "track-lanes-after-toggle", "Single track").await;
    let before = lanes_viewport(driver, graph).await;
    assert_eq!(before["count_accuracy"], "exact");
    assert!(
        before["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|clip| clip["track_id"] == graph.source_track)
    );
    driver.screenshot("multitrack-before-drag").await;
    driver.mark().await;
    driver.drag(from, to).await;
    let moved = driver.observed("clips.move").await;
    graph.accept(&moved);
    driver.loaded(8).await;
    let after = lanes_viewport(driver, graph).await;
    let find_moved = |value: &Value| {
        value["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == first_id)
            .unwrap()
            .clone()
    };
    let expected_first = find_moved(&before);
    let actual_first = find_moved(&after);
    let at: nw_domain::time::Rational =
        serde_json::from_value(actual_first["sequence_start"].clone()).unwrap();
    let clock = nw_domain::time::Rational::new(25, 1).unwrap();
    let tick = nw_domain::projects::grid_tick(at, clock).unwrap();
    assert!((12..=16).contains(&tick));
    let mut expected = expected_first.clone();
    expected["sequence_start"] = json!(at);
    assert_eq!(actual_first, expected);
    let other_rows = |value: &Value| {
        value["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["id"] != first_id)
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(
        other_rows(&before),
        other_rows(&after),
        "A drag changes exactly the captured clip geometry"
    );
    let undo = activate(driver, undo_x, undo_y, "history.undo", 8).await;
    graph.accept(&undo);
    let restored = lanes_viewport(driver, graph).await;
    assert_eq!(restored["items"], before["items"]);
    driver.screenshot("multitrack-drag-restored").await;

    driver.click(318, TIMELINE_TOOLBAR_Y).await;
    driver.reveal_sources().await;
    focus_finite_rgba(driver).await;
    driver.replace("0.125, 0.625, 0.375, 1").await;
    for value in ["1", "1", "0", "1", "1", "1", "0", "1"] {
        field(driver, value).await;
    }
    let arm = painted_gaps::lane_source_label(
        driver,
        "multitrack-source-control",
        "Use source in track lanes",
        338..387,
    )
    .await;
    driver.mark().await;
    driver.click(arm.0, arm.1).await;
    let handle = painted_gaps::lane_source_label(
        driver,
        "multitrack-source-armed",
        "Drag Solid color",
        210..251,
    )
    .await;
    // The armed source handle adds a row above the lanes until the drop.
    let source_lane = (900, 325);
    driver.drag(handle, source_lane).await;
    let placed = driver.observed("clips.place").await;
    graph.accept(&placed);
    driver.loaded(8).await;
    let placed_page = lanes_viewport(driver, graph).await;
    let existing = ids(&restored);
    let new_rows: Vec<_> = placed_page["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| !existing.contains(&id(&row["id"])))
        .collect();
    assert_eq!(new_rows.len(), 1);
    let new_id = id(&new_rows[0]["id"]);
    let existing_rows: Vec<_> = placed_page["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["id"] != new_id)
        .cloned()
        .collect();
    assert_eq!(placed_page["count_accuracy"], "exact");
    assert!(placed_page["next_cursor"].is_null());
    assert_eq!(
        json!(existing_rows),
        restored["items"],
        "Placement must preserve each existing clip row"
    );
    let placed_clip = entity(driver, graph, &new_id).await;
    let placement_start: nw_domain::time::Rational =
        serde_json::from_value(placed_clip["sequence_start"].clone()).unwrap();
    // Both existing 1440 × 861 fixtures placed this exact (900, 325) drop on tick 144.
    assert_eq!(
        nw_domain::projects::grid_tick(placement_start, clock).unwrap(),
        144
    );
    assert_eq!(
        placed_clip["track_id"], graph.source_track,
        "Placed source targets the lane under the pointer"
    );
    assert_eq!(placed_clip["source_range"], range(0, 1));
    assert_eq!(placed_clip["duration"], rational(1));
    let placed_source = entity(driver, graph, &id(&placed_clip["source_id"])).await;
    assert_eq!(placed_source["source_kind"], "solid_color");
    assert_eq!(placed_source["rgba"], json!([0.125, 0.625, 0.375, 1.0]));
    driver.screenshot("multitrack-source-placed").await;
    driver.mark().await;
    driver.drag(from, (609, 298)).await;
    let relocated = driver.observed("clips.move").await;
    graph.accept(&relocated);
    driver.loaded(8).await;
    let moved_clip = entity(driver, graph, &first_id).await;
    let target_start: nw_domain::time::Rational =
        serde_json::from_value(moved_clip["sequence_start"].clone()).unwrap();
    assert!((47..=52).contains(&nw_domain::projects::grid_tick(target_start, clock).unwrap()));
    let mut same_clip = first.clone();
    same_clip["track_id"] = json!(graph.source_track);
    same_clip["owner_id"] = json!(graph.source_track);
    let ownership = same_clip["references"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|reference| reference["role"] == "ownership")
        .unwrap();
    ownership["target"] = json!(graph.source_track);
    same_clip["sequence_start"] = json!(target_start);
    let payload: nw_domain::projects::Clip = serde_json::from_value(same_clip.clone()).unwrap();
    let encoded = serde_json::to_string(&payload).unwrap();
    let fields: std::collections::BTreeMap<String, Box<serde_json::value::RawValue>> =
        serde_json::from_str(&encoded).unwrap();
    let canonical_payload = serde_json::to_vec(&fields).unwrap();
    same_clip["payload_sha256"] = json!(nw_domain::projects::hash(&canonical_payload));
    assert_eq!(
        moved_clip, same_clip,
        "Relocation preserves the clip's identity and source range"
    );
    let after_relocation = lanes_viewport(driver, graph).await;
    let rows = after_relocation["items"].as_array().unwrap();
    assert_eq!(rows.len(), placed_page["items"].as_array().unwrap().len());
    assert_eq!(rows.iter().filter(|row| row["id"] == first_id).count(), 1);
    assert_eq!(
        other_rows(&after_relocation),
        other_rows(&placed_page),
        "Relocation preserves the geometry of every unrelated clip"
    );
    driver.screenshot("multitrack-clip-relocated").await;
    let undo_relocation = activate(driver, undo_x, undo_y, "history.undo", 8).await;
    graph.accept(&undo_relocation);
    let restored_relocation = lanes_viewport(driver, graph).await;
    assert_eq!(restored_relocation["items"], placed_page["items"]);
    driver.screenshot("multitrack-relocation-restored").await;
    driver.write(
        "track-lanes",
        &json!({
            "schema_version": 2, "identity": driver.metadata(), "project": graph.project,
            "sequence": graph.sequence, "target_track": graph.source_track,
            "moved": observed_edit(&moved, "clips.move"), "undo": observed_edit(&undo, "history.undo"),
            "placed": observed_edit(&placed, "clips.place"), "dragged_clip": first_id,
            "moved_start": at, "placed_clip": placed_clip,
            "source_input": {"arm": arm, "drag_handle": handle, "drop": source_lane},
            "relocated": observed_edit(&relocated, "clips.move"), "relocated_clip": moved_clip,
            "undo_relocation": observed_edit(&undo_relocation, "history.undo"),
            "geometry": {
                "before": viewport_fact(&before), "after_move": viewport_fact(&after),
                "after_move_undo": viewport_fact(&restored), "after_place": viewport_fact(&placed_page),
                "after_relocation": viewport_fact(&after_relocation),
                "after_relocation_undo": viewport_fact(&restored_relocation),
            }
        }),
    );
    super::painted_gaps::verify(driver, graph, &restored_relocation).await;
    edge_trim::verify(driver, graph, &first_id, (undo_x, undo_y)).await;
}
