//! Exercise actual clip group link, unlink and history input.
use super::*;

async fn place_group_solid<D: Driver>(driver: &mut D, start: &str) -> Observation {
    driver.click(318, 100).await;
    driver.click(316, 140).await; // Selecting Finite solid focuses the RGBA input.
    driver.screenshot("group-solid-focused").await;
    driver.replace("0.7, 0.3, 0.2, 1").await;
    for value in ["1", "1", "0", "1", "1", "1", start, "1"] {
        field(driver, value).await;
    }
    driver.mark().await;
    driver.key(Key::Tab).await;
    driver.key(Key::Space).await;
    let placed = driver.observed("clips.place").await;
    driver.loaded(8).await;
    placed
}
async fn group_clip<D: Driver>(
    driver: &mut D,
    graph: &Graph,
    row: usize,
    clip: &Value,
    binding: &Value,
    group: Option<&str>,
) -> Value {
    let page = viewport(driver, graph, &graph.solid_track).await;
    let captured_row = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .position(|item| item["id"] == clip["id"])
        .expect("The exact placed clip remains in the captured viewport");
    assert_eq!(
        captured_row, row,
        "Fixed fixture member ordering is unchanged"
    );
    // Actual inspection retires/reloads through the normal UI path. Independent
    // reads then reuse that member's clip/source bindings within the same eight.
    if driver.browser() {
        select_clip(driver, captured_row).await;
    } else {
        activate(
            driver,
            320,
            190 + captured_row as u32 * 86,
            "projects.list",
            8,
        )
        .await;
    }
    let actual = entity(driver, graph, &id(&clip["id"])).await;
    let mut expected = clip.clone();
    expected["link_group_id"] = json!(group);
    // These fresh UI-placed clips have only the known Clip payload fields.
    // Canonical update sorts top-level raw fields, retaining typed nested JSON.
    // Derive the intended payload digest from the pre-edit fields, never actual.
    let payload: nw_domain::projects::Clip = serde_json::from_value(expected.clone()).unwrap();
    let encoded = serde_json::to_string(&payload).unwrap();
    let fields: std::collections::BTreeMap<String, Box<serde_json::value::RawValue>> =
        serde_json::from_str(&encoded).unwrap();
    let canonical_payload = serde_json::to_string(&fields).unwrap();
    expected["payload_sha256"] = json!(nw_domain::projects::hash(canonical_payload.as_bytes()));
    assert_eq!(
        actual["payload_sha256"], expected["payload_sha256"],
        "Canonical digest must match the independently expected clip payload"
    );
    assert_eq!(
        actual, expected,
        "Topology must preserve exact identity, geometry and source binding"
    );
    assert_eq!(entity(driver, graph, &id(&binding["id"])).await, *binding);
    actual
}
pub(super) async fn clip_group_journey<D: Driver>(driver: &mut D, graph: &mut Graph, name: &str) {
    let started = Instant::now();
    let mut evidence = Vec::new();
    select_track(driver, 3, 0, 8, "group-before-solid-track").await;
    let original = ids(&viewport(driver, graph, &graph.solid_track).await);
    assert_eq!(original, vec![graph.left.clone()]);
    let mut clips = Vec::new();
    let mut bindings = Vec::new();
    let mut known = original;
    for (start, end) in [(0, 1), (2, 3)] {
        let placed = place_group_solid(driver, &start.to_string()).await;
        assert_eq!(
            placed.expected_revision.as_deref(),
            Some(graph.revision.as_str())
        );
        graph.accept(&placed);
        evidence.push(placed.evidence("clips.place"));
        let current = ids(&viewport(driver, graph, &graph.solid_track).await);
        let added: Vec<_> = current.iter().filter(|id| !known.contains(id)).collect();
        assert_eq!(added.len(), 1);
        let clip = entity(driver, graph, added[0]).await;
        clip_at(&clip, start, end, 0, 1);
        assert_eq!(clip["sequence_id"], graph.sequence);
        assert_eq!(clip["track_id"], graph.solid_track);
        assert!(clip["link_group_id"].is_null());
        let binding = entity(driver, graph, &id(&clip["source_id"])).await;
        assert_eq!(binding["source_kind"], "solid_color");
        clips.push(clip);
        bindings.push(binding);
        known = current;
    }
    assert_eq!(known.len(), 3);
    let page = viewport(driver, graph, &graph.solid_track).await;
    assert_eq!(page["items"][0]["id"], clips[0]["id"]);
    assert_eq!(page["items"][1]["id"], clips[1]["id"]);
    driver.screenshot("group-two-ui-placed-solids").await;
    // Use the rendered checkbox centers for native X11. The native rows are
    // 86 pixels apart. Chrome retains its qualified WebDriver targets.
    let (seed_targets, link_target, unlink_target) = if driver.browser() {
        ([(1048, 184), (1048, 278)], None, None)
    } else {
        (
            [(1036, 190), (1036, 276)],
            Some((1228, 381)),
            Some((1280, 381)),
        )
    };
    for (x, y) in seed_targets {
        driver.click(x, y).await;
    }
    driver.screenshot("group-two-seeds-selected").await;
    let linked = if let Some((x, y)) = link_target {
        activate(driver, x, y, "clips.link", 0).await
    } else {
        driver.click(1298, 351).await;
        tab(driver, 5).await;
        driver.mark().await;
        driver.key(Key::Space).await;
        driver.observed("clips.link").await
    };
    assert_eq!(
        linked.expected_revision.as_deref(),
        Some(graph.revision.as_str())
    );
    graph.accept(&linked);
    evidence.push(linked.evidence("clips.link"));
    driver.loaded(8).await;
    // Link preserves the primary inspection of the second placed clip. Reading
    // that member reuses its loaded binding before real per-member inspection.
    let inspected = entity(driver, graph, &id(&clips[1]["id"])).await;
    let group = id(&inspected["link_group_id"]);
    nw_domain::projects::validate_id(&group).unwrap();
    for (row, (clip, binding)) in clips.iter().zip(&bindings).enumerate() {
        group_clip(driver, graph, row, clip, binding, Some(&group)).await;
    }
    driver.screenshot("group-linked").await;
    // Accepted revision cleared seeds. The inspected linked clip remains, and
    // Unlink must expand its component.
    let unlinked = if let Some((x, y)) = unlink_target {
        activate(driver, x, y, "clips.unlink", 0).await
    } else {
        driver.click(1298, 351).await;
        tab(driver, 4).await;
        driver.mark().await;
        driver.key(Key::Space).await;
        driver.observed("clips.unlink").await
    };
    assert_eq!(
        unlinked.expected_revision.as_deref(),
        Some(graph.revision.as_str())
    );
    graph.accept(&unlinked);
    evidence.push(unlinked.evidence("clips.unlink"));
    driver.loaded(8).await;
    for (row, (clip, binding)) in clips.iter().zip(&bindings).enumerate() {
        group_clip(driver, graph, row, clip, binding, None).await;
    }
    driver.screenshot("group-unlinked").await;
    driver.mark().await;
    driver.key(Key::CtrlZ).await;
    let undo = driver.observed("history.undo").await;
    assert_eq!(undo.code, "OK");
    driver.loaded(8).await;
    assert_eq!(
        undo.expected_revision.as_deref(),
        Some(graph.revision.as_str())
    );
    graph.accept(&undo);
    evidence.push(undo.evidence("history.undo"));
    for (row, (clip, binding)) in clips.iter().zip(&bindings).enumerate() {
        group_clip(driver, graph, row, clip, binding, Some(&group)).await;
    }
    driver.screenshot("group-undo-same-identity").await;
    driver.mark().await;
    driver.key(Key::CtrlShiftZ).await;
    let redo = driver.observed("history.redo").await;
    assert_eq!(redo.code, "OK");
    driver.loaded(8).await;
    assert_eq!(
        redo.expected_revision.as_deref(),
        Some(graph.revision.as_str())
    );
    graph.accept(&redo);
    evidence.push(redo.evidence("history.redo"));
    for (row, (clip, binding)) in clips.iter().zip(&bindings).enumerate() {
        group_clip(driver, graph, row, clip, binding, None).await;
    }
    driver.screenshot("group-redo-unlinked").await;
    // Retire the capture, then really restart the native application / Chrome
    // page. The normal catalog opens Solid C as the first authoritative track.
    let catalog_y = if driver.browser() { 95 } else { 80 };
    activate(driver, 70, catalog_y, "projects.list", 0).await;
    evidence.push(driver.reopen().await);
    driver.mark().await;
    driver.click(358, 13).await;
    assert_eq!(driver.observed("projects.list").await.code, "OK");
    let catalog = read(driver, "projects.list", json!({"limit":64}), None).await;
    assert_eq!(catalog["items"].as_array().unwrap().len(), 1);
    assert_eq!(catalog["items"][0]["name"], name);
    assert_eq!(catalog["items"][0]["id"], graph.project);
    driver.screenshot("group-reopened-catalog").await;
    driver.mark().await;
    tab(driver, 3).await;
    driver.key(Key::Space).await;
    driver.observed("projects.list").await;
    driver.loaded(8).await;
    assert_eq!(
        ids(&viewport(driver, graph, &graph.solid_track).await),
        known
    );
    for (row, (clip, binding)) in clips.iter().zip(&bindings).enumerate() {
        group_clip(driver, graph, row, clip, binding, None).await;
    }
    driver.screenshot("group-reopened-unlinked").await;
    assert!(evidence.len() <= 8);
    let input_targets = if let (Some(link), Some(unlink)) = (link_target, unlink_target) {
        json!({"selection_rows":seed_targets,"link":link,"unlink":unlink})
    } else {
        json!({"selection_rows":seed_targets,"link":"split numerator then five Tabs and Space","unlink":"split numerator then four Tabs and Space"})
    };
    driver.write("link-unlink", &json!({"schema_version":1,"identity":driver.metadata(),"elapsed_ms":started.elapsed().as_millis().to_string(),"project_id":graph.project,"revision":graph.revision,"sequence_id":graph.sequence,"track_id":graph.solid_track,"clips_before":clips,"source_bindings":bindings,"group_id_restored_exactly_by_undo":group,"observations":evidence,"input_targets":input_targets,"oracle":"Actual OS/WebDriver placements, selection, Link, Unlink, Undo and Redo; independent canonical entity/source queries; actual application/page reopen","source_variant":"two finite solid_color bindings on one video track","not_qualified":["mixed registered audio/video","direct-link components","cross-track selection input","full C_M1","decoded preview","full editor","full v1"]}));
    track_lanes::run(driver, graph, &clips[0]).await;
}
