//! Verify a painted Chrome contribution edit against its durable result and program pixels.
use super::{
    Driver, Graph, Observation, entity, id,
    painted_gaps::{inspector_label, toolbar_label},
    rational, read, refresh, select_clip, summary,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use nw_domain::{
    preview::{HEIGHT, OBSERVE_COMMAND, RGBA_BYTES, WIDTH},
    projects::{clip_participation::COMMAND, hash},
};
use serde_json::{Value, json};
use std::{fs::File, path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

const UNDO: &str = "history.undo";
const INSPECTOR: std::ops::Range<u32> = 626..826;
const ENABLED: &str = "Inspected clip is enabled";
const DISABLED: &str = "Inspected clip is disabled";

pub(super) async fn verify<D: Driver>(
    driver: &mut D,
    graph: &mut Graph,
    linked: &[Value],
    bindings: &[Value],
    unlink_target: (u32, u32),
) {
    let proof = tokio::time::timeout(
        Duration::from_secs(100),
        journey(driver, graph, linked, bindings, unlink_target),
    )
    .await
    .expect("The bounded Chrome clip contribution journey did not settle");
    driver.write("clip-contribution", &proof);
}

async fn journey<D: Driver>(
    driver: &mut D,
    graph: &mut Graph,
    linked: &[Value],
    bindings: &[Value],
    unlink_target: (u32, u32),
) -> Value {
    assert_eq!(linked.len(), 2);
    assert_eq!(linked.len(), bindings.len());
    assert!(linked.iter().all(|clip| clip["enabled"] == true));
    let first = id(&linked[0]["id"]);
    let second = id(&linked[1]["id"]);
    let mut members = [first, second.clone()];
    members.sort_unstable();
    let baseline = frame(driver, graph, "contribution-baseline-frame", Some(&second)).await;

    driver.scroll_inspector(900).await;
    let disclosure = "contribution-disclosure";
    let open = inspector_label(driver, disclosure, "Clip contribution", INSPECTOR, None).await;
    driver.click(open.0, open.1).await;
    let before_toggle = "contribution-toggle-before";
    let (toggle, toggle_target, toggle_view) =
        tokio::time::timeout(Duration::from_secs(18), async {
            let view = fresh_view(driver, graph).await;
            driver.scroll_inspector(900).await;
            let target = inspector_label(
                driver,
                before_toggle,
                "Toggle each",
                INSPECTOR,
                Some(ENABLED),
            )
            .await;
            driver.mark().await;
            driver.click(target.0, target.1).await;
            (driver.observed(COMMAND).await, target, view)
        })
        .await
        .expect("Toggle each did not complete in the fresh view");
    let toggle_commit = accept(graph, &toggle, &members);
    assert_eq!(
        toggle_commit["input"],
        json!({"clip_ids":[second],"enabled":"toggle_each","link_policy":"expand"}),
        "Only the inspected clip seeds the actual browser request"
    );
    let toggle_journal = &toggle_commit["journal"];
    assert_eq!(
        toggle_journal["original_patch_id"],
        toggle_journal["operation_id"]
    );
    driver.loaded(8).await;

    driver.scroll_inspector(900).await;
    let disabled = "contribution-disabled";
    inspector_label(
        driver,
        disabled,
        "Clip contribution",
        INSPECTOR,
        Some(DISABLED),
    )
    .await;
    let muted_frame = frame(driver, graph, "contribution-muted-frame", None).await;
    members_at(driver, graph, linked, bindings, false).await;

    let before_undo = "contribution-undo-before";
    let (undo, undo_target, undo_view) = tokio::time::timeout(Duration::from_secs(18), async {
        let view = fresh_view(driver, graph).await;
        let target = toolbar_label(driver, before_undo, "Undo").await;
        driver.mark().await;
        driver.click(target.0, target.1).await;
        (driver.observed(UNDO).await, target, view)
    })
    .await
    .expect("Undo did not complete in the fresh view");
    let undo_commit = accept(graph, &undo, &members);
    assert_ne!(toggle_view, undo_view);
    assert_ne!(toggle.request_id, undo.request_id);
    assert_ne!(toggle.receipt, undo.receipt);
    assert_eq!(
        undo_commit["journal"]["original_patch_id"], toggle_journal["operation_id"],
        "Undo must compensate for this accepted contribution edit"
    );
    driver.loaded(8).await;
    driver.scroll_inspector(900).await;
    let restored = "contribution-restored";
    inspector_label(
        driver,
        restored,
        "Clip contribution",
        INSPECTOR,
        Some(ENABLED),
    )
    .await;
    let restored_frame = frame(driver, graph, "contribution-restored-frame", Some(&second)).await;
    members_at(driver, graph, linked, bindings, true).await;

    driver.scroll_inspector(-900).await;
    let next = "contribution-unlink-restored";
    let visible_unlink = inspector_label(driver, next, "Unlink", 447..476, None).await;
    assert!(visible_unlink.0.abs_diff(unlink_target.0) <= 12);
    assert!(visible_unlink.1.abs_diff(unlink_target.1) <= 5);
    json!({
        "schema_version":1, "identity":driver.metadata(), "project_id":graph.project,
        "sequence_id":graph.sequence, "linked_clips":members,
        "bound_source_ids":[bindings[0]["id"],bindings[1]["id"]],
        "disclosure":{"point":open,"png":image_name(driver, disclosure)},
        "actions":[
            {"pointer":toggle_target,"capture":toggle_view,"painted_png":image_name(driver, before_toggle),
                "completion":toggle.evidence(COMMAND),"committed":toggle_commit},
            {"pointer":undo_target,"capture":undo_view,"painted_png":image_name(driver, before_undo),
                "completion":undo.evidence(UNDO),"committed":undo_commit},
        ],
        "inspector_paints":[image_name(driver, disabled),image_name(driver, restored)],
        "program_frames":[baseline,muted_frame,restored_frame],
        "returned_unlink":{"point":visible_unlink,"png":image_name(driver, next)},
    })
}

async fn fresh_view<D: Driver>(driver: &mut D, graph: &Graph) -> String {
    // A real Refresh retires the prior view and reloads the captured project.
    refresh(driver, 8).await;
    id(&summary(driver, graph).await["snapshot_id"])
}

fn accept<'a>(graph: &mut Graph, change: &'a Observation, members: &[String; 2]) -> &'a Value {
    assert_eq!(
        change.expected_revision.as_deref(),
        Some(graph.revision.as_str())
    );
    graph.accept(change);
    let committed = change
        .committed_edit
        .as_ref()
        .expect("Durable Chrome edit acceptance");
    let mut changed: Vec<_> = committed["journal"]["changed_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(id)
        .collect();
    changed.sort_unstable();
    assert_eq!(changed.as_slice(), members);
    committed
}

async fn members_at<D: Driver>(
    driver: &mut D,
    graph: &Graph,
    linked: &[Value],
    bindings: &[Value],
    enabled: bool,
) {
    for (row, (baseline, binding)) in linked.iter().zip(bindings).enumerate() {
        // Each selection retires the previous capture, leaving room for this member's bindings.
        select_clip(driver, row).await;
        let mut expected = baseline.clone();
        expected["enabled"] = json!(enabled);
        assert_eq!(entity(driver, graph, &id(&baseline["id"])).await, expected);
        assert_eq!(entity(driver, graph, &id(&binding["id"])).await, *binding);
    }
}

async fn frame<D: Driver>(driver: &mut D, graph: &Graph, name: &str, clip: Option<&str>) -> Value {
    // Source C masks the first solid at 0 seconds. Only the second solid covers 2 seconds.
    let target = json!({"kind":"timeline_frame","project_id":graph.project,
        "sequence_id":graph.sequence,"revision":graph.revision,"at":rational(2)});
    let result = read(
        driver,
        OBSERVE_COMMAND,
        json!({
            "kind":"still","target":target,"frame_selection":"exact_sequence_grid",
            "source_policy":"original_required","display_profile":"timeline_monitor_rgba8",
            "fit":"contain","encoding":{"format":"png"},"delivery":"inline"
        }),
        None,
    )
    .await;
    let metadata = &result["metadata"];
    assert_eq!(metadata["target"], target);
    assert_eq!(metadata["mime_type"], "image/png");
    assert_eq!(metadata["width"], WIDTH);
    assert_eq!(metadata["height"], HEIGHT);
    assert_eq!(
        metadata["timeline"]["interval"],
        json!({"start":rational(2),"end":{"num":"51","den":"25"}})
    );
    let (origin, rgba): (Value, [u8; 4]) = match clip {
        Some(clip) => (
            json!({"kind":"solid_color","clip_id":clip}),
            [179, 77, 51, 255],
        ),
        None => (json!({"kind":"gap"}), [0, 0, 0, 255]),
    };
    assert_eq!(metadata["timeline"]["origin"], origin);
    assert!(metadata["source_sha256"].is_null());
    assert!(metadata["timeline"]["original_source_pts"].is_null());
    assert!(metadata["timeline"]["mapped_source_pts"].is_null());
    let encoded = result["png_base64"].as_str().unwrap();
    assert!(encoded.len() <= 128 * 1024);
    let png = STANDARD.decode(encoded).unwrap();
    assert!((24..=96 * 1024).contains(&png.len()));
    assert_eq!(&png[..16], b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR");
    assert_eq!(png[16..20], (WIDTH as u32).to_be_bytes());
    assert_eq!(png[20..24], (HEIGHT as u32).to_be_bytes());
    assert_eq!(metadata["encoded_byte_count"], png.len());
    assert_eq!(metadata["encoded_sha256"], hash(&png));
    let path = driver.screenshot_path(name);
    std::fs::write(&path, png).unwrap();
    let pixels = decode_pixels(&path).await;
    let (pixels_rgba, remainder) = pixels.as_chunks::<4>();
    assert!(remainder.is_empty(), "Incomplete RGBA pixel in {name}");
    assert!(
        pixels_rgba.iter().all(|pixel| *pixel == rgba),
        "Exact timeline color differs in {name}"
    );
    json!({"metadata":metadata,"png":image_name(driver, name),
        "rgba_sha256":hash(&pixels),"expected_rgba":rgba,"decoded_pixels":WIDTH*HEIGHT})
}

async fn decode_pixels(path: &Path) -> Vec<u8> {
    let output = nw_platform::process::run_readonly(
        Path::new("/usr/bin/convert"),
        &[
            "-limit", "thread", "1", "-limit", "memory", "32MiB", "-limit", "map", "0", "-limit",
            "disk", "0", "png:-", "-alpha", "on", "-depth", "8", "rgba:-",
        ]
        .map(str::to_owned),
        Duration::from_secs(5),
        RGBA_BYTES,
        File::open(path).unwrap(),
        CancellationToken::new(),
    )
    .await
    .expect("Decode the bounded contribution PNG");
    assert_eq!(output.exit_code, Some(0));
    assert_eq!(output.diagnostic_bytes, 0);
    assert_eq!(output.stdout.len(), RGBA_BYTES);
    output.stdout
}

fn image_name<D: Driver>(driver: &D, name: &str) -> String {
    driver
        .screenshot_path(name)
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned()
}
