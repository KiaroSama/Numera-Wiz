//! Verify a linked AAF saved from the existing real Projects desktop and Chrome journeys.
use super::{Driver, Graph, painted_gaps, range, read};
use nw_domain::interchange::{BinaryTrackExport, MAX_BINARY_BYTES, decode_binary_document};
use serde_json::json;
use std::{path::Path, process::Output, time::Duration};
use tokio::time::{Instant, sleep, timeout};

const COMMAND: &str = "interchange.aaf.export";
const INSPECTOR: [u32; 4] = [1100, 45, 1430, 730];

pub(super) async fn verify<D: Driver>(driver: &mut D, graph: &Graph, asset: &str, physical: u32) {
    if driver.browser() && std::env::var_os("NW_BROWSER_SAVE").is_none() {
        return;
    }
    let result = read(
        driver,
        COMMAND,
        json!({
            "sequence_id": graph.sequence,
            "track_id": graph.source_track,
            "revision": graph.revision,
            "range": range(0, 8),
        }),
        Some(&graph.project),
    )
    .await;
    let accepted: BinaryTrackExport = serde_json::from_value(result).unwrap();
    assert_eq!(accepted.project_id.as_str(), graph.project);
    assert_eq!(accepted.sequence_id.as_str(), graph.sequence);
    assert_eq!(accepted.track_id.as_str(), graph.source_track);
    assert_eq!(accepted.revision.to_string(), graph.revision);
    assert_eq!(json!(accepted.range), range(0, 8));
    let expected = decode_binary_document(&accepted.document_base64, MAX_BINARY_BYTES).unwrap();
    assert!(expected.starts_with(&[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]));
    assert_eq!(
        nw_domain::projects::hash(&expected),
        accepted.document_sha256
    );
    assert_eq!(accepted.sources.len(), 1);
    assert_eq!(accepted.sources[0].asset_id, asset);
    assert_eq!(accepted.sources[0].stream_index, physical);

    let (x, y) = reveal_aaf(driver).await;
    driver.click(x, y).await;
    let (px, py) = wait_for_painted(driver, "linked-aaf-prepare", &["Prepare track export"]).await;
    driver.mark().await;
    driver.click(px, py).await;
    let observed = driver.observed(COMMAND).await;
    assert_eq!(observed.code, "OK");
    assert!(observed.receipt.is_none());

    let (sx, sy) = wait_for_painted(
        driver,
        "linked-aaf-save-control",
        &["Save AAF", "Save A A F"],
    )
    .await;
    let output = driver
        .screenshot_path("linked-aaf-saved")
        .with_extension("aaf");
    assert!(
        !output.exists(),
        "Save qualification requires a fresh destination"
    );
    assert!(
        dialog().await.is_none(),
        "An earlier OS picker is still visible"
    );
    driver.click(sx, sy).await;
    let picker = Instant::now();
    let window = loop {
        if let Some(window) = dialog().await {
            break window;
        }
        assert!(
            picker.elapsed() < Duration::from_secs(12),
            "The real Save AAF click did not open an OS picker"
        );
        sleep(Duration::from_millis(100)).await;
    };
    let screenshot = driver.screenshot_path("linked-aaf-os-picker");
    assert!(
        timeout(
            Duration::from_secs(5),
            tokio::process::Command::new("/usr/bin/import")
                .args(["-window", &window])
                .arg(&screenshot)
                .kill_on_drop(true)
                .status(),
        )
        .await
        .unwrap()
        .unwrap()
        .success()
    );
    save_as(&window, &output).await;
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if std::fs::metadata(&output).is_ok_and(|metadata| metadata.len() == expected.len() as u64)
        {
            let bytes = std::fs::read(&output).unwrap();
            if bytes == expected {
                break;
            }
        }
        assert!(
            Instant::now() < deadline,
            "Saved AAF differs from the independently captured export"
        );
        sleep(Duration::from_millis(100)).await;
    }
    driver.write(
        "linked-aaf-save",
        &json!({
            "schema_version":1,
            "identity":driver.metadata(),
            "project":graph.project,
            "revision":graph.revision,
            "sequence":graph.sequence,
            "track":graph.source_track,
            "range":accepted.range,
            "media_bindings":accepted.sources,
            "sha256":accepted.document_sha256,
            "bytes":expected.len(),
            "file":output.file_name().unwrap(),
            "os_picker_png":screenshot.file_name().unwrap(),
            "owner":observed.evidence(COMMAND),
            "prepare_pointer":[px,py],
            "save_pointer":[sx,sy],
            "oracle":"Real painted AAF input and OS Save picker delivered the exact independently captured linked AAF bytes from the same track and revision."
        }),
    );
    driver.click(x, y).await;
    driver.scroll_inspector(-900).await;
}

async fn reveal_aaf<D: Driver>(driver: &mut D) -> (u32, u32) {
    let labels = &["AAF", "A A F"];
    driver.scroll_inspector(-900).await;
    for _ in 0..7 {
        if let Some((x, y)) =
            painted_gaps::painted_control(driver, "linked-aaf-disclosure", labels, INSPECTOR).await
            && y <= 620
        {
            return (x, y);
        }
        driver.scroll_inspector(400).await;
    }
    panic!("No uniquely painted AAF disclosure in the Projects inspector")
}

async fn wait_for_painted<D: Driver>(driver: &mut D, capture: &str, labels: &[&str]) -> (u32, u32) {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if let Some(point) = painted_gaps::painted_control(driver, capture, labels, INSPECTOR).await
        {
            return point;
        }
        assert!(
            Instant::now() < deadline,
            "No unique painted control {labels:?}"
        );
        sleep(Duration::from_millis(125)).await;
    }
}

async fn xdo(args: &[&str]) -> Output {
    timeout(
        Duration::from_secs(5),
        tokio::process::Command::new("/usr/bin/xdotool")
            .args(args)
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("Linked interchange picker input deadline")
    .expect("Linked interchange picker input")
}

async fn dialog() -> Option<String> {
    let response = xdo(&[
        "search",
        "--onlyvisible",
        "--name",
        "^([Ss]ave|[Ff]ile|[Cc]hoose|Warning: this site can see edits you make)",
    ])
    .await;
    if !response.status.success() {
        return None;
    }
    let windows = String::from_utf8(response.stdout).unwrap();
    windows.lines().last().map(str::to_owned)
}

async fn key(key: &str) {
    assert!(
        xdo(&["key", "--clearmodifiers", key])
            .await
            .status
            .success()
    );
}

async fn save_as(window: &str, path: &Path) {
    assert!(
        xdo(&["windowactivate", "--sync", window])
            .await
            .status
            .success()
    );
    key("ctrl+l").await;
    key("ctrl+a").await;
    assert!(
        xdo(&[
            "type",
            "--clearmodifiers",
            "--delay",
            "1",
            path.to_str().unwrap()
        ])
        .await
        .status
        .success()
    );
    key("Return").await;
    sleep(Duration::from_millis(250)).await;
    if dialog().await.is_some() {
        key("alt+s").await;
    }
}
