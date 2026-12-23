//! Observe the native and paired Chrome copy-only subsequence controls.
use super::{
    Driver, Graph, Key, PAGE, clip_at, entity, ids, painted_gaps::painted_control, read, summary,
    viewport,
};
use nw_domain::{
    commands::{ProjectRef, Request, Response},
    projects::{
        Clip, EntityId, Track,
        subsequence::{COMMAND, Input},
    },
    time::{Rational, TimeRange},
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const SOURCE: &str = "C:filmcraft:sequence.makeSubsequence";
const CORPUS: &str =
    include_str!("../../../../../docs/research-pack/research_v7/donor-commands-coverage-v7.csv");
const CSV_SHA256: &str = "8a232aec464c54a78e9a1aca4a68122b701e8ed798d3a6dc81dc67846483e44e";
const ROW_SHA256: &str = "6f20d838bd0a3e5a22d62b4d26e368169aa54f2816194d3cf79d7aebd29e3dd7";
const CHROME_NAME: &str = "Chrome retained slice";
const NATIVE_NAME: &str = "Native retained slice";
const CANVAS: [u32; 4] = [264, 143, 710, 656];
const COPY: &str = "Copy visible range to new sequence";

pub(super) async fn verify<D: Driver>(
    driver: &mut D,
    graph: &mut Graph,
    original_id: &str,
    jobs: &[String],
) {
    let report = tokio::time::timeout(
        Duration::from_secs(45),
        verify_controls(driver, graph, original_id, jobs),
    )
    .await
    .expect("The bounded painted subsequence journey did not settle");
    driver.write("annex-c-subsequence", &report);
}

async fn verify_controls<D: Driver>(
    driver: &mut D,
    graph: &mut Graph,
    original_id: &str,
    jobs: &[String],
) -> Value {
    let browser = driver.browser();
    let name = if browser { CHROME_NAME } else { NATIVE_NAME };
    let selected = TimeRange {
        start: Rational::new(6, 25).unwrap(),
        end: Rational::new(19, 25).unwrap(),
    };
    let before = summary(driver, graph).await;
    let original = entity(driver, graph, original_id).await;
    clip_at(&original, 0, 1, 0, 1);
    let original_clip: Clip = serde_json::from_value(original.clone()).unwrap();
    assert_eq!(original_clip.sequence_id.as_str(), graph.sequence);
    assert_eq!(original_clip.track_id.as_str(), graph.source_track);
    assert!(original_clip.link_group_id.is_none());
    let track = entity(driver, graph, &graph.source_track).await;
    let typed_track: Track = serde_json::from_value(track.clone()).unwrap();
    assert_eq!(track["name"], "Source C");
    assert_eq!(typed_track.grid, Rational::new(25, 1).unwrap());
    let original_sequence = entity(driver, graph, &graph.sequence).await;
    let unselected = entity(driver, graph, &graph.left).await;
    assert_eq!(unselected["track_id"], graph.solid_track);
    assert_ne!(graph.left, original_id);
    let original_viewport = viewport(driver, graph, &graph.source_track).await;
    let before_ids = ids(&original_viewport);
    assert_eq!(typed_track.clip_count, before_ids.len());
    assert!(before_ids.contains(&original_id.to_owned()));
    let intersecting = read(
        driver,
        "sequences.inspect",
        json!({"projection":"viewport","sequence_id":graph.sequence,
            "track_ids":[graph.source_track],"range":selected,"revision":graph.revision,"limit":8}),
        Some(&graph.project),
    )
    .await;
    assert_eq!(intersecting["project_revision"], graph.revision);
    assert!(intersecting["next_cursor"].is_null());
    assert_eq!(ids(&intersecting), [original_id.to_owned()]);
    let before_bin = bin(driver, graph).await;

    // Match Frame leaves this range panel open in Chrome. The native lane
    // journey restores its collapsed geometry before the last clip trim.
    if !browser {
        let open = locate(
            driver,
            "subsequence-open-range",
            "Visible sequence range (exact seconds)",
            CANVAS,
        )
        .await;
        driver.click(open.0, open.1).await;
    }
    let start = locate(
        driver,
        "subsequence-range-start",
        "Start",
        [270, 164, 470, 322],
    )
    .await;
    driver.click(start.0 + 48, start.1).await;
    driver.replace("6").await;
    for value in ["25", "19", "25"] {
        driver.key(Key::Tab).await;
        driver.replace(value).await;
    }
    let apply = locate(
        driver,
        "subsequence-range-ready",
        "Apply visible range",
        CANVAS,
    )
    .await;
    driver.mark().await;
    driver.click(apply.0, apply.1).await;
    assert_eq!(driver.observed("projects.list").await.code, "OK");
    // The strict interior still selects the same visible occurrence after reload.
    driver.loaded(8).await;

    let toggle = locate(driver, "subsequence-disclosure", "Make subsequence", CANVAS).await;
    driver.click(toggle.0, toggle.1).await;
    let name_label = locate(driver, "subsequence-name", "New sequence name", CANVAS).await;
    driver.click(name_label.0 + 108, name_label.1).await;
    driver.replace(name).await;
    let check = locate(
        driver,
        "subsequence-track",
        "Source C",
        [273, name_label.1 + 7, 545, name_label.1 + 95],
    )
    .await;
    driver.click(check.0, check.1).await;
    let submit = locate(driver, "subsequence-before-copy", COPY, CANVAS).await;
    driver.mark().await;
    driver.click(submit.0, submit.1).await;

    let accepted = driver.observed(COMMAND).await;
    let base = graph.revision.clone();
    assert_eq!(accepted.expected_revision.as_deref(), Some(base.as_str()));
    graph.accept(&accepted);
    let commit = accepted.committed_edit.as_ref().unwrap();
    let receipt = accepted.receipt.as_deref().unwrap();
    assert_eq!(uuid::Uuid::parse_str(receipt).unwrap().to_string(), receipt);
    let input = Input {
        sequence_id: EntityId::parse(graph.sequence.clone()).unwrap(),
        track_ids: vec![original_clip.track_id.clone()],
        range: selected,
        name: name.into(),
        source_removal: false,
    };
    input.validate().unwrap();
    let encoded_input = serde_json::to_value(&input).unwrap();
    let mut request = Request::query(COMMAND, encoded_input.clone());
    request.request_id = accepted.request_id.clone();
    request.project = Some(ProjectRef {
        id: graph.project.clone(),
        expected_revision: Some(base.clone()),
    });
    let request_digest = request.structural_digest();
    let binding = if browser {
        let actual: Input = serde_json::from_value(commit["input"].clone()).unwrap();
        actual.validate().unwrap();
        assert_eq!(serde_json::to_value(actual).unwrap(), encoded_input);
        let response: Response = serde_json::from_value(commit["response"].clone()).unwrap();
        assert!(response.ok);
        assert_eq!(response.request_id, accepted.request_id);
        assert_eq!(response.receipt_id, accepted.receipt);
        assert_eq!(commit["journal"]["before_revision"], base);
        assert_eq!(commit["journal"]["after_revision"], graph.revision);
        json!({"kind":"canonical_browser_request"})
    } else {
        let audit = &commit["committed_audit"];
        assert_eq!(audit["canonical_request_sha256"], request_digest);
        assert_eq!(audit["request_id"], accepted.request_id);
        assert_eq!(audit["project"], graph.project);
        assert_eq!(audit["before_revision"], base);
        assert_eq!(audit["after_revision"], graph.revision);
        assert_eq!(audit["receipt_id"], receipt);
        json!({"kind":"native_accepted_canonical_digest","audit":audit,"owner":commit["owner"]})
    };
    driver.loaded(8).await;
    driver.screenshot("subsequence-after-copy").await;

    let after = summary(driver, graph).await;
    let after_bin = bin(driver, graph).await;
    let prior = ids(&before_bin);
    let current = after_bin["items"].as_array().unwrap();
    let new_items: Vec<_> = current
        .iter()
        .filter(|row| !prior.iter().any(|id| row["id"] == id.as_str()))
        .collect();
    let [copied] = new_items.as_slice() else {
        panic!("Expected exactly one independently captured new sequence");
    };
    assert_eq!(current.len(), prior.len() + 1);
    assert_eq!(copied["kind"], "sequence");
    assert_eq!(copied["name"], name);
    let copy = copied["id"].as_str().unwrap();
    assert_ne!(copy, graph.sequence);
    let tracks = read(
        driver,
        "sequences.inspect",
        json!({"projection":"track_page","sequence_id":copy,"revision":graph.revision,"limit":8}),
        Some(&graph.project),
    )
    .await;
    assert_eq!(tracks["project_revision"], graph.revision);
    assert!(tracks["next_cursor"].is_null());
    let [copied_track] = tracks["items"].as_array().unwrap().as_slice() else {
        panic!("Expected exactly the selected new track");
    };
    let copy_track = copied_track["id"].as_str().unwrap();
    assert_ne!(copy_track, graph.source_track);
    assert_eq!(copied_track["kind"], "video");
    assert_eq!(copied_track["clip_count"], 1);
    if browser {
        let created = &commit["response"]["result"]["created"];
        assert_eq!(created["sequence_id"], copy);
        assert_eq!(created["tracks"], json!([{"id":copy_track,"kind":"video"}]));
    }
    assert_eq!(
        after["sequence_count"].as_u64().unwrap(),
        before["sequence_count"].as_u64().unwrap() + 1
    );
    assert_eq!(entity(driver, graph, original_id).await, original);
    assert_eq!(entity(driver, graph, &graph.left).await, unselected);
    assert_eq!(entity(driver, graph, &graph.source_track).await, track);
    assert_eq!(
        entity(driver, graph, &graph.sequence).await,
        original_sequence
    );
    assert_eq!(
        viewport(driver, graph, &graph.source_track).await["items"],
        original_viewport["items"]
    );
    let duration = selected.end.checked_sub(selected.start).unwrap();
    let copy_view = read(
        driver,
        "sequences.inspect",
        json!({"projection":"viewport","sequence_id":copy,"track_ids":[copy_track],
            "range":{"start":Rational::ZERO,"end":duration},"revision":graph.revision,"limit":8}),
        Some(&graph.project),
    )
    .await;
    assert_eq!(copy_view["project_revision"], graph.revision);
    assert!(copy_view["next_cursor"].is_null());
    let [row] = copy_view["items"].as_array().unwrap().as_slice() else {
        panic!("Expected a single cropped copied occurrence");
    };
    let copy_id = row["id"].as_str().unwrap();
    assert_ne!(copy_id, original_id);
    let visible = entity(driver, graph, copy_id).await;
    let clip: Clip = serde_json::from_value(visible.clone()).unwrap();
    assert_eq!(clip.sequence_id.as_str(), copy);
    assert_eq!(clip.track_id.as_str(), copy_track);
    assert_eq!(clip.sequence_start, Rational::ZERO);
    assert_eq!(clip.source_range.start, selected.start);
    assert_eq!(clip.source_range.end, selected.end);
    assert_eq!(clip.duration, duration);
    assert_eq!(clip.rate, original_clip.rate);
    assert_eq!(clip.source_id, original_clip.source_id);
    assert_ne!(clip.occurrence_id, original_clip.occurrence_id);
    assert_eq!(entity(driver, graph, copy).await["name"], name);
    assert_eq!(
        ids(&read(driver, "jobs.list", json!({"limit":PAGE}), None).await),
        jobs
    );

    assert_eq!(nw_domain::projects::hash(CORPUS.as_bytes()), CSV_SHA256);
    let source = CORPUS.lines().nth(629).unwrap();
    assert_eq!(nw_domain::projects::hash(source.as_bytes()), ROW_SHA256);
    assert!(source.contains("source_removal=false") && source.contains(COMMAND));
    let mut report = json!({
        "schema_version":1,"surface":if browser {"browser-gui"} else {"native-gui"},
        "identity":driver.metadata(),
        "source_row":{"id":SOURCE,"domain":"CD24","assignment":"source_removal=false",
            "csv_line":630,"csv_sha256":CSV_SHA256,"line_sha256_excluding_eol":ROW_SHA256},
        "pointer":{"range":apply,"disclosure":toggle,"track":check,"copy":submit,
            "before_png":driver.screenshot_path("subsequence-before-copy").file_name().unwrap(),
            "after_png":driver.screenshot_path("subsequence-after-copy").file_name().unwrap()},
        "observed":accepted.evidence(COMMAND),"request_binding":binding,
        "actual_input":input,"canonical_request_sha256":request_digest,
        "original_unchanged":{"sequence":original_sequence,"track":track,"clip":original},
        "copied":visible,"copied_track":copied_track,
        "source_gate_credit":false,"release_qualified":false
    });
    if browser {
        report["accepted_response"] = commit["response"].clone();
        report["journal"] = commit["journal"].clone();
    }
    assert!(serde_json::to_vec(&report).unwrap().len() <= 16 * 1024);
    report
}

async fn bin<D: Driver>(driver: &mut D, graph: &Graph) -> Value {
    let result = read(
        driver,
        "projects.inspect",
        json!({"projection":"bin_page","bin_id":graph.bin,"revision":graph.revision,"limit":PAGE}),
        Some(&graph.project),
    )
    .await;
    assert_eq!(result["project_revision"], graph.revision);
    assert!(result["next_cursor"].is_null());
    result
}

async fn locate<D: Driver>(
    driver: &mut D,
    screenshot: &str,
    name: &str,
    bounds: [u32; 4],
) -> (u32, u32) {
    let start = Instant::now();
    loop {
        if let Some(point) = painted_control(driver, screenshot, &[name], bounds).await {
            return point;
        }
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "No painted subsequence control: {name}"
        );
        tokio::time::sleep(Duration::from_millis(125)).await;
    }
}
