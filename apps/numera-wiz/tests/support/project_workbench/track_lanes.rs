//! Real native and WebDriver inputs for the shared multitrack timeline.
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
    // The browser's 1440 × 861 Vazirmatn layout places the toolbar and lane
    // clip lower than the native harness coordinates.
    let (toolbar_y, clip_y, relocation_lane_y, toggle_x, undo_x) = if driver.browser() {
        (128, 262, 298, 524, 398)
    } else {
        (104, 222, 255, 512, 396)
    };
    let from = (448, clip_y);
    let to = (493, clip_y);
    activate(driver, toggle_x, toolbar_y, "projects.list", 8).await;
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
    let undo = activate(driver, undo_x, toolbar_y, "history.undo", 8).await;
    graph.accept(&undo);
    let restored = lanes_viewport(driver, graph).await;
    assert_eq!(restored["items"], before["items"]);
    driver.screenshot("multitrack-drag-restored").await;

    let place_source_y = if driver.browser() { toolbar_y } else { 100 };
    driver.click(318, place_source_y).await;
    let finite_solid_y = if driver.browser() { 150 } else { 140 };
    driver.click(316, finite_solid_y).await;
    driver.replace("0.7, 0.3, 0.2, 1").await;
    for value in ["1", "1", "0", "1", "1", "1", "0", "1"] {
        field(driver, value).await;
    }
    let (from_source, second_track) = if driver.browser() {
        driver.click(357, 364).await;
        ((314, 230), (900, 325))
    } else {
        tab(driver, 2).await;
        driver.key(Key::Space).await;
        ((316, 189), (900, 275))
    };
    driver.screenshot("multitrack-source-armed").await;
    driver.mark().await;
    driver.drag(from_source, second_track).await;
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
    let placed_clip = entity(driver, graph, &new_id).await;
    assert_eq!(
        placed_clip["track_id"], graph.source_track,
        "Placed source targets the lane under the pointer"
    );
    assert_eq!(placed_clip["source_range"], range(0, 1));
    assert_eq!(placed_clip["duration"], rational(1));
    driver.screenshot("multitrack-source-placed").await;
    driver.mark().await;
    driver.drag(from, (609, relocation_lane_y)).await;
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
    driver.screenshot("multitrack-clip-relocated").await;
    let undo_relocation = activate(driver, undo_x, toolbar_y, "history.undo", 8).await;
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
}
